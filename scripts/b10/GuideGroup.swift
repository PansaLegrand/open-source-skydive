// Disposable AppKit test. All input below is from the parent test process.
import AppKit
let app = NSApplication.shared
app.setActivationPolicy(.regular)
func sample(_ title: String, _ label: String) -> NSWindow {
    let w = NSWindow(contentRect:NSRect(x:120,y:180,width:520,height:280),
                     styleMask:[.titled,.resizable,.closable],backing:.buffered,defer:false)
    w.title = title
    w.isReleasedWhenClosed = false
    let b = NSButton(title:label,target:nil,action:nil)
    b.frame = NSRect(x:30,y:60,width:200,height:44)
    w.contentView?.addSubview(b)
    return w
}
let parent = sample("Skydive group root","Start")
let other = sample("Skydive group sibling","Bystander")
let earlier = sample("Settings","Preexisting panel")
earlier.setFrameOrigin(NSPoint(x:230,y:260))
let child = sample("Skydive sheet","Next step")
DispatchQueue.main.async {
    earlier.orderFront(nil)
    parent.makeKeyAndOrderFront(nil)
    app.activate(ignoringOtherApps:true)
}
DispatchQueue.global().async {
    while let line=readLine() {
        DispatchQueue.main.async {
            switch line {
            case "sheet": parent.beginSheet(child)
            case "earlier": earlier.makeKeyAndOrderFront(nil)
            case "sibling":
                parent.endSheet(child)
                other.makeKeyAndOrderFront(nil)
            default: app.terminate(nil)
            }
        }
    }
    DispatchQueue.main.async {app.terminate(nil)}
}
DispatchQueue.main.asyncAfter(deadline:.now()+25) {app.terminate(nil)}
app.run()
