import AppKit

let source = NSImage(contentsOfFile: CommandLine.arguments[1])!
let stage = URL(fileURLWithPath: CommandLine.arguments[2])
let icons = stage.appendingPathComponent("Checker.iconset")
try FileManager.default.createDirectory(at: icons, withIntermediateDirectories: true)
func export(_ size: Int, _ padding: Int, _ target: URL) throws {
    let image = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: size, pixelsHigh: size,
        bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
        colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: image)
    let side = size - 2 * padding
    source.draw(in: NSRect(x: padding, y: padding, width: side, height: side))
    NSGraphicsContext.restoreGraphicsState()
    try image.representation(using: .png, properties: [:])!.write(to: target)
}
for n in [16, 32, 128, 256, 512] {
    for scale in [1, 2] {
        let suffix = scale == 1 ? "" : "@2x"
        try export(n * scale, n * scale / 12, icons.appendingPathComponent("icon_\(n)x\(n)\(suffix).png"))
    }
}
try export(118, 20, stage.appendingPathComponent("Resources/Logo.png"))
