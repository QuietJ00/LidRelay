import AppKit
import SwiftUI
import QuartzCore

// The two open corners and diagonal of the menu mark. Only opacity moves.
final class RelayMarkView:NSView {
    private let strokes=(0..<3).map{_ in CAShapeLayer()}
    var working=false {didSet {if oldValue != working {syncMotion()}}}
    override init(frame:NSRect) {
        super.init(frame:frame);wantsLayer=true;setAccessibilityElement(false)
        for s in strokes {s.fillColor=nil;s.lineCap = .round;s.lineJoin = .round;layer?.addSublayer(s)}
        updateInk()
    }
    required init?(coder:NSCoder){nil}
    override func hitTest(_ point:NSPoint)->NSView? {nil}
    private func updateInk(){
        effectiveAppearance.performAsCurrentDrawingAppearance {
            let color=NSColor.labelColor.cgColor
            CATransaction.begin();CATransaction.setDisableActions(true)
            for s in strokes {s.strokeColor=color};CATransaction.commit()
        }
    }
    override func viewDidChangeEffectiveAppearance(){super.viewDidChangeEffectiveAppearance();updateInk()}
    override func viewDidMoveToWindow(){super.viewDidMoveToWindow();needsLayout=true;syncMotion()}
    override func layout(){
        super.layout()
        let k=min(bounds.width,bounds.height)/16
        guard k>0 else {return}
        let corner=CGMutablePath();corner.move(to:CGPoint(x:2,y:10.75))
        corner.addLine(to:CGPoint(x:2,y:5.5));corner.addQuadCurve(to:CGPoint(x:4.5,y:3),control:CGPoint(x:2,y:3))
        corner.addLine(to:CGPoint(x:8.25,y:3));corner.addQuadCurve(to:CGPoint(x:10.75,y:4.25),control:CGPoint(x:9.7,y:3))
        let bridge=CGMutablePath();bridge.move(to:CGPoint(x:6.25,y:6.25));bridge.addLine(to:CGPoint(x:9.75,y:9.75))
        var flip=CGAffineTransform(a:-1,b:0,c:0,d:-1,tx:16,ty:16)
        let paths:[CGPath]=[corner,bridge,corner.copy(using:&flip)!]
        var scale=CGAffineTransform(scaleX:k,y:k)
        CATransaction.begin();CATransaction.setDisableActions(true)
        for (i,s) in strokes.enumerated(){s.frame=bounds;s.contentsScale=window?.backingScaleFactor ?? 2;s.path=paths[i].copy(using:&scale);s.lineWidth=k*(i==1 ? 2.25:2.5)}
        CATransaction.commit()
    }
    private func syncMotion(){
        for (i,s) in strokes.enumerated(){
            guard working,window != nil else {s.removeAnimation(forKey:"relay");continue}
            guard s.animation(forKey:"relay")==nil else {continue}
            let a=CAKeyframeAnimation(keyPath:"opacity")
            a.values=[0.55,0.55,1,0.55,0.55];a.keyTimes=[0,0.15,0.40,0.74,1]
            a.calculationMode = .cubic;a.duration=1.7;a.repeatCount = .infinity
            a.beginTime=CACurrentMediaTime()-1.7+Double(i)*0.17
            s.add(a,forKey:"relay")
        }
    }
}
struct RelayGlyph:NSViewRepresentable {
    let working:Bool
    func makeNSView(context:Context)->RelayMarkView { RelayMarkView(frame:.zero) }
    func updateNSView(_ v:RelayMarkView,context:Context){v.working=working}
    static func dismantleNSView(_ v:RelayMarkView,coordinator:()){v.working=false}
}

// Replaces the status icon in place. Only the arc rotates, never the row or its text.
struct JobActivityRing: View {
    let queued: Bool
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @PanelState private var rotating = false

    var body: some View {
        ZStack {
            Circle().stroke(Color.secondary.opacity(0.24), lineWidth: 1.5)
            Circle().trim(from: 0, to: queued ? 0.29 : 0.62)
                .stroke(queued ? Color.secondary : Color.accentColor,
                        style: StrokeStyle(lineWidth: 1.5, lineCap: .round))
                .rotationEffect(.degrees(rotating ? 270 : -90))
                .animation(rotating ? .linear(duration: 1.65)
                    .repeatForever(autoreverses: false) : nil, value: rotating)
        }
        .frame(width: 10, height: 10)
        .accessibilityHidden(true)
        .onAppear { rotating = !reduceMotion }
        .onChange(of: reduceMotion) { _, reduced in rotating = !reduced }
        .onDisappear { rotating = false }
    }
}
