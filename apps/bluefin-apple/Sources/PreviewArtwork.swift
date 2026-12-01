import SwiftUI

/// Original vector artwork for the bundled preview. No remote artwork or account is used.
struct PreviewArtwork: View {
    let music: Bool
    var body: some View {
        GeometryReader { geometry in
            ZStack {
                LinearGradient(colors: music
                    ? [BluefinStyle.brand, BluefinStyle.deepNavy]
                    : [BluefinStyle.deepNavy, BluefinStyle.brand],
                    startPoint: .topLeading, endPoint: .bottomTrailing)
                Circle().fill(BluefinStyle.moonSilver.opacity(0.8))
                    .frame(width: geometry.size.width * 0.17, height: geometry.size.width * 0.17)
                    .position(x: geometry.size.width * 0.72, y: geometry.size.height * 0.28)
                Canvas { context, size in
                    for layer in 0..<5 {
                        let y = size.height * (0.48 + Double(layer) * 0.11)
                        var wave = Path()
                        wave.move(to: CGPoint(x: 0, y: y))
                        wave.addCurve(to: CGPoint(x: size.width, y: y - size.height * 0.06),
                                      control1: CGPoint(x: size.width * 0.35, y: y - size.height * 0.24),
                                      control2: CGPoint(x: size.width * 0.62, y: y + size.height * 0.20))
                        wave.addLine(to: CGPoint(x: size.width, y: size.height))
                        wave.addLine(to: CGPoint(x: 0, y: size.height)); wave.closeSubpath()
                        let color = music ? BluefinStyle.brand : BluefinStyle.deepNavy
                        context.fill(wave, with: .color(color.opacity(0.4 + Double(layer) * 0.1)))
                    }
                }
            }.clipped()
        }.accessibilityHidden(true)
    }
}
