//! Lightweight Axum + SQLite sync server for Drift.
//!
//! `drift-sync` exposes a minimal, platform-agnostic HTTP API designed for
//! Drift's desktop TUI and any future mobile clients (Android, iOS):
//!
//! - `GET /health` — liveness probe returning `{ "status": "ok", "notes": <active_count> }`
//! - `POST /sync` — stateless delta synchronization accepting
//!   [`drift_core::sync::SyncRequest`] and returning
//!   [`drift_core::sync::SyncResponse`].
//!
//! # Persistence & SQLite Design
//! Notes are stored in a single SQLite table (`notes`) configured in WAL mode
//! (`PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;`) for crash
//! durability and non-blocking readers:
//!
//! - `id TEXT PRIMARY KEY` — stable client-generated base-36 note ID
//! - `content`, `tags_json`, `pinned`, `created_at`, `updated_at`, `deleted_at`
//! - `server_updated_ms INTEGER NOT NULL` (indexed) — authoritative server UTC
//!   epoch millisecond timestamp recorded whenever a row is inserted or updated
//!
//! # Conflict Resolution & Clock-Skew Safety
//! Every `POST /sync` call executes inside a single SQLite transaction:
//! 1. Each incoming note is normalized (`tags` re-extracted from `content`) and
//!    compared against any existing row via [`drift_core::sync::should_replace`]
//!    (per-note Last-Write-Wins on `max(updatedAt, deletedAt)` with
//!    deterministic tie-breaking).
//! 2. Winning rows are upserted with `server_updated_ms = now_ms`.
//! 3. Delta queries filter on `server_updated_ms >= parse_timestamp_ms(since) - 5_000`,
//!    meaning a client whose device clock lags behind other devices will still
//!    have its newly uploaded notes stamped with the server's current clock so
//!    other clients never miss them on subsequent delta pulls.
//!
//! # Authentication
//! When `--token <SECRET>` or `DRIFT_SYNC_TOKEN` is configured, `POST /sync`
//! requires `Authorization: Bearer <SECRET>` verified via [`constant_time_eq`].
//! `GET /health` remains unauthenticated so container/uptime probes can monitor
//! liveness without holding credentials.

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::Utc;
use drift_core::model::{Note, parse_timestamp_ms};
use drift_core::sync::{SyncRequest, SyncResponse, normalize_note, should_replace};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// Safety cushion (5 seconds) subtracted from `since` when selecting server
/// rows so concurrent in-flight writes near the boundary are never missed.
const SERVER_DELTA_CUSHION_MS: i64 = 5_000;

/// Shared Axum router state holding the mutex-guarded SQLite connection and
/// optional Bearer authentication secret.
#[derive(Clone)]
struct ServerState {
    db: Arc<Mutex<Connection>>,
    token: Option<String>,
}

/// Runtime server configuration resolved from CLI flags and environment variables.
///
/// Precedence: CLI flags override environment variables, which override built-in
/// defaults (`127.0.0.1:8787`, `drift-sync.db`, no auth token).
struct Config {
    bind: String,
    db_path: PathBuf,
    token: Option<String>,
}

impl Config {
    /// Parse `--bind`/`DRIFT_SYNC_BIND`, `--db`/`DRIFT_SYNC_DB`, and
    /// `--token`/`DRIFT_SYNC_TOKEN`. Exits cleanly on `-h`/`--help`.
    fn from_args_and_env() -> Self {
        let mut bind = std::env::var("DRIFT_SYNC_BIND").unwrap_or_else(|_| "127.0.0.1:8787".into());
        let mut db_path = PathBuf::from(
            std::env::var("DRIFT_SYNC_DB").unwrap_or_else(|_| "drift-sync.db".into()),
        );
        let mut token = std::env::var("DRIFT_SYNC_TOKEN")
            .ok()
            .filter(|s| !s.trim().is_empty());

        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "-b" | "--bind" => {
                    if let Some(v) = args.next() {
                        bind = v;
                    }
                }
                "-d" | "--db" => {
                    if let Some(v) = args.next() {
                        db_path = PathBuf::from(v);
                    }
                }
                "-t" | "--token" => {
                    if let Some(v) = args.next() {
                        token = if v.trim().is_empty() { None } else { Some(v) };
                    }
                }
                "-h" | "--help" => {
                    println!("drift-sync — Local-first Drift sync server (Axum + SQLite)\n");
                    println!("Usage: drift-sync [--bind <addr>] [--db <path>] [--token <secret>]\n");
                    println!("Options:");
                    println!("  -b, --bind <addr>    Listen address (default: 127.0.0.1:8787, env: DRIFT_SYNC_BIND)");
                    println!("  -d, --db <path>      SQLite database file (default: drift-sync.db, env: DRIFT_SYNC_DB)");
                    println!("  -t, --token <secret> Optional Bearer auth token (env: DRIFT_SYNC_TOKEN)");
                    println!("  -h, --help           Show this help message");
                    std::process::exit(0);
                }
                _ => {}
            }
        }

        Self {
            bind,
            db_path,
            token,
        }
    }
}

/// Initialize the SQLite database in WAL mode and ensure the `notes` table and
/// `idx_notes_server_updated_ms` index exist.
fn init_db(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         CREATE TABLE IF NOT EXISTS notes (
             id TEXT PRIMARY KEY,
             content TEXT NOT NULL,
             tags_json TEXT NOT NULL,
             pinned INTEGER NOT NULL DEFAULT 0,
             created_at TEXT NOT NULL,
             updated_at TEXT NOT NULL,
             deleted_at TEXT,
             server_updated_ms INTEGER NOT NULL
         );
         CREATE INDEX IF NOT EXISTS idx_notes_server_updated_ms
             ON notes(server_updated_ms);",
    )
}

/// Assemble the Axum [`Router`] wiring `GET /health` and `POST /sync`.
fn build_router(state: ServerState) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/sync", post(handle_sync))
        .with_state(state)
}

/// JSON body returned by `GET /health`.
#[derive(Serialize)]
struct HealthResponse {
    status: &'static str,
    notes: i64,
}

/// `GET /health` handler returning active (non-tombstone) note count.
async fn health(State(state): State<ServerState>) -> Result<Json<HealthResponse>, StatusCode> {
    let conn = state
        .db
        .lock()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM notes WHERE deleted_at IS NULL", [], |row| {
            row.get(0)
        })
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(HealthResponse {
        status: "ok",
        notes: count,
    }))
}

/// Constant-time byte-slice comparison used to verify Bearer tokens without
/// leaking prefix match timing.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Validate `Authorization: Bearer <token>` against `expected_token` when set.
fn check_auth(headers: &HeaderMap, expected_token: Option<&str>) -> bool {
    let Some(expected) = expected_token else {
        return true;
    };
    let Some(raw) = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()) else {
        return false;
    };
    let Some(provided) = raw.strip_prefix("Bearer ") else {
        return false;
    };
    constant_time_eq(provided.trim().as_bytes(), expected.trim().as_bytes())
}

/// `POST /sync` handler: authenticates the caller, merges incoming notes inside
/// a SQLite transaction via per-note LWW, and returns all server notes updated
/// since the client's `since` cursor alongside the authoritative `serverTime`.
async fn handle_sync(
    State(state): State<ServerState>,
    headers: HeaderMap,
    Json(req): Json<SyncRequest>,
) -> Result<Json<SyncResponse>, (StatusCode, String)> {
    if !check_auth(&headers, state.token.as_deref()) {
        return Err((
            StatusCode::UNAUTHORIZED,
            "Invalid or missing bearer token".into(),
        ));
    }

    let mut conn = state
        .db
        .lock()
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "DB lock poisoned".into()))?;

    let now = Utc::now();
    let now_iso = now.to_rfc3339();
    let now_ms = now.timestamp_millis();

    let tx = conn
        .transaction()
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("DB error: {e}")))?;

    for incoming in req.notes {
        let candidate = normalize_note(incoming);
        if candidate.id.trim().is_empty() {
            continue;
        }
        let existing = load_note_by_id(&tx, &candidate.id)
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("DB read error: {e}")))?;

        let should_write = match existing {
            None => true,
            Some(ref cur) => should_replace(cur, &candidate),
        };

        if should_write {
            let tags_json = serde_json::to_string(&candidate.tags).unwrap_or_else(|_| "[]".into());
            tx.execute(
                "INSERT INTO notes (id, content, tags_json, pinned, created_at, updated_at, deleted_at, server_updated_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(id) DO UPDATE SET
                    content = excluded.content,
                    tags_json = excluded.tags_json,
                    pinned = excluded.pinned,
                    created_at = excluded.created_at,
                    updated_at = excluded.updated_at,
                    deleted_at = excluded.deleted_at,
                    server_updated_ms = excluded.server_updated_ms",
                params![
                    candidate.id,
                    candidate.content,
                    tags_json,
                    i64::from(candidate.pinned),
                    candidate.created_at,
                    candidate.updated_at,
                    candidate.deleted_at,
                    now_ms,
                ],
            )
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("DB write error: {e}")))?;
        }
    }

    let remote_notes = query_notes_since(&tx, req.since.as_deref())
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("DB query error: {e}")))?;

    tx.commit()
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("DB commit error: {e}")))?;

    Ok(Json(SyncResponse {
        server_time: now_iso,
        notes: remote_notes,
    }))
}

/// Map a 7-column `SELECT` row from `notes` into a domain [`Note`].
fn row_to_note(row: &rusqlite::Row<'_>) -> rusqlite::Result<Note> {
    let tags_json: String = row.get(2)?;
    let tags: Vec<String> = serde_json::from_str(&tags_json).unwrap_or_default();
    let pinned_int: i64 = row.get(3)?;
    Ok(Note {
        id: row.get(0)?,
        content: row.get(1)?,
        tags,
        pinned: pinned_int != 0,
        created_at: row.get(4)?,
        updated_at: row.get(5)?,
        deleted_at: row.get(6)?,
    })
}

/// Fetch a single note (active or tombstone) by primary key `id`.
fn load_note_by_id(conn: &Connection, id: &str) -> rusqlite::Result<Option<Note>> {
    conn.query_row(
        "SELECT id, content, tags_json, pinned, created_at, updated_at, deleted_at
         FROM notes WHERE id = ?1",
        params![id],
        row_to_note,
    )
    .optional()
}

/// Query all notes (including tombstones) modified at or after `since` minus
/// `SERVER_DELTA_CUSHION_MS`, or the entire table when `since` is `None`.
fn query_notes_since(conn: &Connection, since: Option<&str>) -> rusqlite::Result<Vec<Note>> {
    let cutoff = since
        .filter(|s| !s.trim().is_empty())
        .map(|s| parse_timestamp_ms(s).saturating_sub(SERVER_DELTA_CUSHION_MS));

    let mut notes = Vec::new();
    match cutoff {
        None => {
            let mut stmt = conn.prepare(
                "SELECT id, content, tags_json, pinned, created_at, updated_at, deleted_at
                 FROM notes ORDER BY server_updated_ms DESC",
            )?;
            let rows = stmt.query_map([], row_to_note)?;
            for row in rows {
                notes.push(row?);
            }
        }
        Some(ms) => {
            let mut stmt = conn.prepare(
                "SELECT id, content, tags_json, pinned, created_at, updated_at, deleted_at
                 FROM notes WHERE server_updated_ms >= ?1 ORDER BY server_updated_ms DESC",
            )?;
            let rows = stmt.query_map(params![ms], row_to_note)?;
            for row in rows {
                notes.push(row?);
            }
        }
    }
    Ok(notes)
}

/// Entrypoint: parses configuration, opens/initializes SQLite, binds TCP, and
/// serves until `Ctrl+C`.
#[tokio::main]
async fn main() {
    let cfg = Config::from_args_and_env();
    if let Some(parent) = cfg.db_path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).expect("failed to create DB parent directory");
    }

    let conn = Connection::open(&cfg.db_path).expect("failed to open SQLite database");
    init_db(&conn).expect("failed to initialize SQLite schema");

    let auth_status = if cfg.token.is_some() {
        "Bearer token enabled"
    } else {
        "open (no token set — pass --token or DRIFT_SYNC_TOKEN for production)"
    };

    let state = ServerState {
        db: Arc::new(Mutex::new(conn)),
        token: cfg.token,
    };

    let app = build_router(state);
    let listener = tokio::net::TcpListener::bind(&cfg.bind)
        .await
        .expect("failed to bind sync server address");

    println!(
        "drift-sync listening on http://{} (db: {}, auth: {})",
        cfg.bind,
        cfg.db_path.display(),
        auth_status
    );

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .expect("server error");
}

/// Wait for `Ctrl+C` (`SIGINT`) so Axum drains in-flight requests and SQLite
/// flushes cleanly before process exit.
async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;
    use drift_core::sync::{apply_sync_response, build_sync_request};

    #[tokio::test]
    async fn two_clients_sync_create_edit_and_delete_tombstone() {
        let conn = Connection::open_in_memory().unwrap();
        init_db(&conn).unwrap();
        let state = ServerState {
            db: Arc::new(Mutex::new(conn)),
            token: Some("secret123".into()),
        };

        let mut auth = HeaderMap::new();
        auth.insert(
            header::AUTHORIZATION,
            HeaderValue::from_static("Bearer secret123"),
        );

        // Unauthorized request is rejected
        let unauth = handle_sync(
            State(state.clone()),
            HeaderMap::new(),
            Json(SyncRequest {
                since: None,
                notes: vec![],
            }),
        )
        .await;
        assert!(matches!(unauth, Err((StatusCode::UNAUTHORIZED, _))));

        // Client A creates a note and syncs
        let mut client_a = vec![Note::new("From TUI #sync".into())];
        let req_a = build_sync_request(&client_a, None);
        let Json(resp_a) = handle_sync(State(state.clone()), auth.clone(), Json(req_a))
            .await
            .unwrap();
        let cursor_a = resp_a.server_time.clone();

        // Client B starts empty, syncs, and receives Client A's note
        let mut client_b: Vec<Note> = vec![];
        let req_b = build_sync_request(&client_b, None);
        let Json(resp_b) = handle_sync(State(state.clone()), auth.clone(), Json(req_b))
            .await
            .unwrap();
        let outcome_b = apply_sync_response(&client_b, &resp_b);
        client_b = outcome_b.notes;
        assert_eq!(client_b.len(), 1);
        assert_eq!(client_b[0].content, "From TUI #sync");

        // Client B soft-deletes the note and syncs
        std::thread::sleep(std::time::Duration::from_millis(5));
        client_b[0].mark_deleted();
        let req_b2 = build_sync_request(&client_b, Some(&outcome_b.server_time));
        let _ = handle_sync(State(state.clone()), auth.clone(), Json(req_b2))
            .await
            .unwrap();

        // Client A syncs delta and observes the deletion tombstone
        let req_a2 = build_sync_request(&client_a, Some(&cursor_a));
        let Json(resp_a2) = handle_sync(State(state.clone()), auth.clone(), Json(req_a2))
            .await
            .unwrap();
        let outcome_a2 = apply_sync_response(&client_a, &resp_a2);
        client_a = outcome_a2.notes;
        assert!(client_a[0].is_deleted());
    }
}
