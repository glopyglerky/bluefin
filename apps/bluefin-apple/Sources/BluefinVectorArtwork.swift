import SwiftUI
import CoreGraphics

/// A bounded drawing description from the same Rust encoder used for PNG/SVG exports.
/// Cell coordinates are relative to origin, in units of step. They never encode a new invitation.
struct BluefinQrVector: Decodable, Sendable {
    let version: Int
    let viewBox: [Double]
    let origin: [Double]
    let step: Double
    let decorations: [[Int]]
    let squareModules: [[Int]]
    let roundedModules: [[Int]]
    let background: [Int]
    let paper: [Int]
    let ink: [Int]
    let accent: [Int]
}

enum BluefinQrVectorError: LocalizedError {
    case invalidDrawing
    var errorDescription: String? { "The connection image could not be displayed." }
}

/// Immutable paths and cell origins are prepared when the QR response arrives.
/// Payload boundaries are aligned to the current device pixel grid while drawing.
struct BluefinQrDrawing {
    let origin: CGPoint
    let step: CGFloat
    let decorations: CGPath
    let squareModules: CGPath
    let roundedModules: CGPath
    let moduleOrigins: [CGPoint]
    let background: CGColor
    let paper: CGColor
    let ink: CGColor
    let accent: CGColor

    init(_ vector: BluefinQrVector) throws {
        let groups = [vector.decorations, vector.squareModules, vector.roundedModules]
        let colors = [vector.background, vector.paper, vector.ink, vector.accent]
        guard vector.version == 1, vector.viewBox == [200, 210, 610, 610],
              vector.origin.count == 2, vector.origin.allSatisfy({ $0.isFinite }),
              (200...810).contains(vector.origin[0]), (210...820).contains(vector.origin[1]),
              vector.step.isFinite, vector.step > 0, vector.step <= 20,
              groups.reduce(0, { $0 + $1.count }) <= 262_144,
              !vector.squareModules.isEmpty,
              groups.allSatisfy({ $0.allSatisfy { $0.count == 2 && $0.allSatisfy { (-4096...4096).contains($0) } } }),
              colors.allSatisfy({ $0.count == 3 && $0.allSatisfy { (0...255).contains($0) } }) else {
            throw BluefinQrVectorError.invalidDrawing
        }
        origin = CGPoint(x: vector.origin[0], y: vector.origin[1])
        step = vector.step
        decorations = Self.cells(vector.decorations, rounded: true)
        squareModules = Self.cells(vector.squareModules, rounded: false)
        // At display densities near one pixel per module, square payload cells
        // preserve their full encoded area. Decorative cells remain rounded.
        roundedModules = Self.cells(vector.roundedModules, rounded: false)
        moduleOrigins = (vector.squareModules + vector.roundedModules).map {
            CGPoint(x: $0[0], y: $0[1])
        }
        background = Self.color(vector.background)
        paper = Self.color(vector.paper)
        ink = Self.color(vector.ink)
        accent = Self.color(vector.accent)
    }

    private static func cells(_ coordinates: [[Int]], rounded: Bool) -> CGPath {
        let path = CGMutablePath()
        for cell in coordinates {
            let rect = CGRect(x: cell[0], y: cell[1], width: 1, height: 1)
            if rounded { path.addRoundedRect(in: rect, cornerWidth: 0.32, cornerHeight: 0.32) }
            else { path.addRect(rect) }
        }
        return path
    }

    private static func color(_ rgb: [Int]) -> CGColor {
        CGColor(srgbRed: CGFloat(rgb[0]) / 255, green: CGFloat(rgb[1]) / 255,
                blue: CGFloat(rgb[2]) / 255, alpha: 1)
    }
}

/// The original cubic paths, using the Rust QR renderer's cropped canvas for both states.
/// Keeping one transform also keeps the waves stationary when the fin becomes a QR code.
enum BluefinBrandDrawing {
    static let canvas = CGRect(x: 200, y: 210, width: 610, height: 610)
    static let ink = CGColor(srgbRed: 6.0 / 255, green: 23.0 / 255, blue: 39.0 / 255, alpha: 1)
    static let paper = CGColor(srgbRed: 204.0 / 255, green: 208.0 / 255, blue: 211.0 / 255, alpha: 1)
    static let accent = CGColor(srgbRed: 130.0 / 255, green: 137.0 / 255, blue: 165.0 / 255, alpha: 1)

    static let fin: CGPath = {
        let path = CGMutablePath()
        path.move(to: CGPoint(x: 225, y: 604))
        path.addCurve(to: CGPoint(x: 620, y: 239), control1: CGPoint(x: 388, y: 534), control2: CGPoint(x: 410, y: 344))
        path.addCurve(to: CGPoint(x: 790, y: 604), control1: CGPoint(x: 580, y: 399), control2: CGPoint(x: 670, y: 554))
        path.addCurve(to: CGPoint(x: 225, y: 604), control1: CGPoint(x: 560, y: 554), control2: CGPoint(x: 420, y: 687))
        path.closeSubpath()
        return path
    }()

    static let waves: CGPath = {
        let path = CGMutablePath()
        for baseline in [724.0, 784.0] {
            path.move(to: CGPoint(x: 235, y: baseline))
            path.addCurve(to: CGPoint(x: 790, y: baseline - 12),
                          control1: CGPoint(x: 430, y: baseline + 65),
                          control2: CGPoint(x: 575, y: baseline - 80))
        }
        return path
    }()

    /// Stabilize near-integer display pitches without reducing a small symbol
    /// to one pixel per module or letting any cell cross the original clearance.
    private static func matrixPlacement(_ qr: BluefinQrDrawing, in context: CGContext) -> (origin: CGPoint, step: CGFloat) {
        let cells = qr.squareModules.boundingBoxOfPath.union(qr.roundedModules.boundingBoxOfPath)
        let original = CGRect(x: qr.origin.x + cells.minX * qr.step,
                              y: qr.origin.y + cells.minY * qr.step,
                              width: cells.width * qr.step, height: cells.height * qr.step)
        let first = context.convertToDeviceSpace(CGPoint(x: original.minX, y: original.minY))
        let xUnit = context.convertToDeviceSpace(CGPoint(x: original.minX + 1, y: original.minY))
        let yUnit = context.convertToDeviceSpace(CGPoint(x: original.minX, y: original.minY + 1))
        let xAxis = CGPoint(x: xUnit.x - first.x, y: xUnit.y - first.y)
        let yAxis = CGPoint(x: yUnit.x - first.x, y: yUnit.y - first.y)
        let scale = abs(xAxis.x)
        guard scale.isFinite, scale > 0, abs(xAxis.y) < 0.000001, abs(yAxis.x) < 0.000001,
              abs(abs(yAxis.y) - scale) < 0.000001 else { return (qr.origin, qr.step) }
        let pitch = qr.step * scale
        let pixelPitch = floor(pitch)
        guard pixelPitch >= 2, (pitch - pixelPitch) / pitch <= 0.04 else {
            return (qr.origin, qr.step)
        }
        let last = context.convertToDeviceSpace(CGPoint(x: original.maxX, y: original.maxY))
        let device = CGRect(x: min(first.x, last.x), y: min(first.y, last.y),
                            width: abs(last.x - first.x), height: abs(last.y - first.y))
        let size = CGSize(width: cells.width * pixelPitch, height: cells.height * pixelPitch)
        let lower = CGPoint(x: ceil(device.minX), y: ceil(device.minY))
        let upper = CGPoint(x: floor(device.maxX - size.width), y: floor(device.maxY - size.height))
        guard lower.x <= upper.x, lower.y <= upper.y else { return (qr.origin, qr.step) }
        let left = min(max((device.midX - size.width / 2).rounded(), lower.x), upper.x)
        let bottom = min(max((device.midY - size.height / 2).rounded(), lower.y), upper.y)
        let corner = CGPoint(x: xAxis.x > 0 ? left : left + size.width,
                             y: yAxis.y > 0 ? bottom : bottom + size.height)
        let origin = context.convertToUserSpace(corner)
        let step = pixelPitch / scale
        let adjusted = CGRect(x: origin.x, y: origin.y,
                              width: cells.width * step, height: cells.height * step)
        guard origin.x.isFinite, origin.y.isFinite, original.contains(adjusted) else {
            return (qr.origin, qr.step)
        }
        return (CGPoint(x: origin.x - cells.minX * step, y: origin.y - cells.minY * step), step)
    }

    /// Adjacent cells use the same rounded device boundary, keeping white gaps
    /// open when the chosen matrix pitch falls between device pixels.
    private static func pixelAlignedModules(_ qr: BluefinQrDrawing, in context: CGContext) -> CGPath? {
        let placement = matrixPlacement(qr, in: context)
        let first = context.convertToDeviceSpace(placement.origin)
        let xUnit = context.convertToDeviceSpace(CGPoint(x: placement.origin.x + 1, y: placement.origin.y))
        let yUnit = context.convertToDeviceSpace(CGPoint(x: placement.origin.x, y: placement.origin.y + 1))
        let xAxis = CGPoint(x: xUnit.x - first.x, y: xUnit.y - first.y)
        let yAxis = CGPoint(x: yUnit.x - first.x, y: yUnit.y - first.y)
        guard first.x.isFinite, first.y.isFinite, xAxis.x.isFinite, yAxis.y.isFinite,
              abs(xAxis.x) > 0, abs(yAxis.y) > 0,
              abs(xAxis.y) < 0.000001, abs(yAxis.x) < 0.000001 else { return nil }
        let path = CGMutablePath()
        for cell in qr.moduleOrigins {
            // Compute shared boundaries from their integer index, never by
            // repeatedly adding a rounded pitch or a preceding cell's edge.
            let lower = context.convertToDeviceSpace(CGPoint(
                x: placement.origin.x + cell.x * placement.step,
                y: placement.origin.y + cell.y * placement.step))
            let upper = context.convertToDeviceSpace(CGPoint(
                x: placement.origin.x + (cell.x + 1) * placement.step,
                y: placement.origin.y + (cell.y + 1) * placement.step))
            let a = context.convertToUserSpace(CGPoint(x: lower.x.rounded(), y: lower.y.rounded()))
            let b = context.convertToUserSpace(CGPoint(x: upper.x.rounded(), y: upper.y.rounded()))
            let rect = CGRect(x: min(a.x, b.x), y: min(a.y, b.y),
                              width: abs(b.x - a.x), height: abs(b.y - a.y))
            if rect.width > 0 && rect.height > 0 { path.addRect(rect) }
        }
        return path
    }

    static func draw(in context: CGContext, rect: CGRect, dark: Bool, qr: BluefinQrDrawing? = nil) {
        let side = min(rect.width, rect.height)
        guard side > 0 else { return }
        context.saveGState()
        defer { context.restoreGState() }
        context.translateBy(x: rect.midX - side / 2, y: rect.midY - side / 2)
        context.scaleBy(x: side / canvas.width, y: side / canvas.height)
        context.translateBy(x: -canvas.minX, y: -canvas.minY)
        context.setAllowsAntialiasing(true)
        context.setShouldAntialias(true)
        context.setFillColor(qr?.background ?? (dark ? ink : paper))
        context.fill(canvas)
        context.setFillColor(qr?.paper ?? (dark ? paper : ink))
        context.addPath(fin)
        context.fillPath()

        if let qr {
            // Only ornament is clipped. Square payload cells share pixel-aligned
            // boundaries while the fin, ornament and waves retain their transform.
            context.saveGState()
            context.addPath(fin)
            context.clip()
            context.translateBy(x: qr.origin.x, y: qr.origin.y)
            context.scaleBy(x: qr.step, y: qr.step)
            context.setFillColor(qr.ink)
            context.addPath(qr.decorations)
            context.fillPath()
            context.restoreGState()

            context.saveGState()
            context.setFillColor(qr.ink)
            context.setShouldAntialias(false)
            if let modules = pixelAlignedModules(qr, in: context) {
                context.addPath(modules)
            } else {
                context.translateBy(x: qr.origin.x, y: qr.origin.y)
                context.scaleBy(x: qr.step, y: qr.step)
                context.addPath(qr.roundedModules)
                context.addPath(qr.squareModules)
            }
            context.fillPath()
            context.restoreGState()
        }

        context.setShouldAntialias(true)
        context.setStrokeColor(qr?.accent ?? accent)
        context.setLineWidth(20)
        context.setLineCap(.round)
        context.addPath(waves)
        context.strokePath()
    }
}

struct BluefinVectorArtwork: View {
    var qr: BluefinQrDrawing? = nil
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        Canvas { context, size in
            context.withCGContext { cg in
                BluefinBrandDrawing.draw(in: cg, rect: CGRect(origin: .zero, size: size),
                                         dark: colorScheme == .dark, qr: qr)
            }
        }
        .aspectRatio(1, contentMode: .fit)
        .accessibilityHidden(true)
    }
}
