import SwiftUI

enum DriftAppearanceMode: String, CaseIterable {
    case dark
    case light

    var colorScheme: ColorScheme {
        self == .dark ? .dark : .light
    }

    mutating func toggle() {
        self = (self == .dark) ? .light : .dark
    }
}

/// Semantic color palette mirroring Drift's Slate + Indigo design system on macOS.
struct DriftPalette {
    let canvas: Color
    let sidebar: Color
    let surface: Color
    let elevated: Color
    let codeBg: Color
    let border: Color
    let borderPinned: Color
    let text: Color
    let textStrong: Color
    let textMuted: Color
    let textDim: Color
    let accent: Color
    let accentBg: Color
    let tagBg: Color
    let tagFg: Color
    let danger: Color
    let toastBg: Color
    let toastFg: Color

    static func forScheme(_ scheme: ColorScheme) -> DriftPalette {
        switch scheme {
        case .dark:
            return DriftPalette(
                canvas: Color(red: 15/255, green: 17/255, blue: 21/255),
                sidebar: Color(red: 19/255, green: 22/255, blue: 28/255),
                surface: Color(red: 22/255, green: 25/255, blue: 32/255),
                elevated: Color(red: 29/255, green: 33/255, blue: 43/255),
                codeBg: Color(red: 13/255, green: 15/255, blue: 19/255),
                border: Color(red: 42/255, green: 49/255, blue: 64/255),
                borderPinned: Color(red: 99/255, green: 102/255, blue: 241/255).opacity(0.5),
                text: Color(red: 226/255, green: 232/255, blue: 240/255),
                textStrong: Color(red: 248/255, green: 250/255, blue: 252/255),
                textMuted: Color(red: 148/255, green: 163/255, blue: 184/255),
                textDim: Color(red: 100/255, green: 116/255, blue: 139/255),
                accent: Color(red: 129/255, green: 140/255, blue: 248/255),
                accentBg: Color(red: 79/255, green: 70/255, blue: 229/255),
                tagBg: Color(red: 99/255, green: 102/255, blue: 241/255).opacity(0.16),
                tagFg: Color(red: 165/255, green: 180/255, blue: 252/255),
                danger: Color(red: 244/255, green: 63/255, blue: 94/255),
                toastBg: Color(red: 241/255, green: 245/255, blue: 249/255),
                toastFg: Color(red: 15/255, green: 23/255, blue: 42/255)
            )
        default:
            return DriftPalette(
                canvas: Color(red: 248/255, green: 249/255, blue: 251/255),
                sidebar: Color(red: 241/255, green: 243/255, blue: 247/255),
                surface: Color.white,
                elevated: Color(red: 241/255, green: 243/255, blue: 246/255),
                codeBg: Color(red: 241/255, green: 245/255, blue: 249/255),
                border: Color(red: 226/255, green: 232/255, blue: 240/255),
                borderPinned: Color(red: 99/255, green: 102/255, blue: 241/255).opacity(0.45),
                text: Color(red: 30/255, green: 41/255, blue: 59/255),
                textStrong: Color(red: 15/255, green: 23/255, blue: 42/255),
                textMuted: Color(red: 100/255, green: 116/255, blue: 139/255),
                textDim: Color(red: 148/255, green: 163/255, blue: 184/255),
                accent: Color(red: 79/255, green: 70/255, blue: 229/255),
                accentBg: Color(red: 79/255, green: 70/255, blue: 229/255),
                tagBg: Color(red: 99/255, green: 102/255, blue: 241/255).opacity(0.10),
                tagFg: Color(red: 79/255, green: 70/255, blue: 229/255),
                danger: Color(red: 225/255, green: 29/255, blue: 72/255),
                toastBg: Color(red: 15/255, green: 23/255, blue: 42/255),
                toastFg: Color(red: 248/255, green: 250/255, blue: 252/255)
            )
        }
    }
}
