// TapeCraft's original mark. Run on macOS with swift scripts/icon.swift.
import AppKit
let image = NSImage(size: NSSize(width: 1024, height: 1024))
image.lockFocusFlipped(true)
func color(_ hex: Int) -> NSColor {
    NSColor(srgbRed: CGFloat((hex >> 16) & 255) / 255, green: CGFloat((hex >> 8) & 255) / 255, blue: CGFloat(hex & 255) / 255, alpha: 1)
}
func rect(_ x: Int,_ y: Int,_ w: Int,_ h: Int,_ r: Int,_ c: Int) {
    color(c).setFill()
    NSBezierPath(roundedRect: NSRect(x:x, y:y, width:w, height:h), xRadius:CGFloat(r), yRadius:CGFloat(r)).fill()
}
func disk(_ x:Int, _ y:Int, _ radius:Int, _ c:Int) {
    color(c).setFill()
    NSBezierPath(ovalIn:NSRect(x:x-radius,y:y-radius,width:radius*2,height:radius*2)).fill()
}
rect(58,58,908,908,202,0x262431)
rect(142,188,740,693,77,0x171720)
rect(142,153,740,693,77,0xb163a3)
rect(142,153,740,148,66,0xcd87bc)
rect(142,246,740,87,0,0xcd87bc)
rect(226,153,572,166,21,0x803570)
rect(245,153,534,146,16,0xfffaff)
rect(283,197,247,26,10,0x312c3b)
rect(283,244,154,15,7,0xb163a3)
for i in [0,1,3,4,7,9,10,12] { rect(567+i*13,188,i%3==0 ? 13:6,75,1,0x312c3b) }
disk(512,570,225,0x8e417e)
disk(512,562,205,0x332a3b)
disk(512,562,162,0x181824)
disk(512,562,138,0xfffaff)
disk(512,562,75,0x332a3b)
disk(512,562,39,0xcd87bc)
for i in [0,1,2] { rect(193,686+32*i,64,13,6,0x803570) }
rect(757,723,74,57,12,0x332a3b)
rect(769,735,30,33,5,0xfffaff)
image.unlockFocus()
guard let data = image.tiffRepresentation, let rep = NSBitmapImageRep(data:data),
      let png = rep.representation(using:.png,properties:[:]) else { exit(1) }
try png.write(to:URL(fileURLWithPath:"assets/tapecraft.png"))
