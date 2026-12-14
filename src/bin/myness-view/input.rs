use super::*;
use myness::panel_keys::panel_code;
define_class!(
    #[unsafe(super=NSView)]
    #[thread_kind=MainThreadOnly]
    pub struct Surface;
    unsafe impl NSObjectProtocol for Surface{}
    unsafe impl NSWindowDelegate for Surface{
        #[unsafe(method(windowDidResignKey:))] fn resign(&self,_:&NSNotification){
            use_view(|v|if v.shown.get()&&!v.options.verify{v.finish(false)})
        }
    }
    unsafe impl NSApplicationDelegate for Surface{
        #[unsafe(method(applicationDidChangeScreenParameters:))] fn change(&self,_:&NSNotification){use_view(|v|v.finish(true))}
    }
    impl Surface{
        #[unsafe(method(acceptsFirstResponder))]fn accepts(&self)->bool{true}
        #[unsafe(method(leave:))]fn leave(&self,_:&NSButton){use_view(|v|v.finish(true))}
        #[unsafe(method(mouseMoved:))]fn moved(&self,e:&NSEvent){pointer(e,None,false)}
        #[unsafe(method(mouseDragged:))]fn dragged(&self,e:&NSEvent){pointer(e,None,false)}
        #[unsafe(method(rightMouseDragged:))]fn right_dragged(&self,e:&NSEvent){pointer(e,None,false)}
        #[unsafe(method(otherMouseDragged:))]fn other_dragged(&self,e:&NSEvent){pointer(e,None,false)}
        #[unsafe(method(mouseDown:))]fn down(&self,e:&NSEvent){pointer(e,Some((1,true)),false)}
        #[unsafe(method(mouseUp:))]fn up(&self,e:&NSEvent){pointer(e,Some((1,false)),false)}
        #[unsafe(method(rightMouseDown:))]fn right_down(&self,e:&NSEvent){pointer(e,Some((3,true)),false)}
        #[unsafe(method(rightMouseUp:))]fn right_up(&self,e:&NSEvent){pointer(e,Some((3,false)),false)}
        #[unsafe(method(otherMouseDown:))]fn other_down(&self,e:&NSEvent){pointer(e,Some((2,true)),false)}
        #[unsafe(method(otherMouseUp:))]fn other_up(&self,e:&NSEvent){pointer(e,Some((2,false)),false)}
        #[unsafe(method(scrollWheel:))]fn scroll(&self,e:&NSEvent){pointer(e,None,true)}
        #[unsafe(method(keyDown:))]fn key_press(&self,e:&NSEvent){key(e,true)}
        #[unsafe(method(keyUp:))]fn key_release(&self,e:&NSEvent){key(e,false)}
        #[unsafe(method(flagsChanged:))]fn modifier(&self,e:&NSEvent){
            let bit=match e.keyCode(){56|60=>17,59|62=>18,58|61=>19,54|55=>20,_=>return};
            key(e,e.modifierFlags().bits()&(1<<bit)!=0);
        }
        #[unsafe(method(performKeyEquivalent:))]fn equivalent(&self,e:&NSEvent)->bool{
            if e.keyCode()==48{return false.into()}
            key(e,true);
            true
        }
    }
);
fn key(e: &NSEvent, down: bool) {
    use_view(|v| {
        if v.options.verify || !v.win.isKeyWindow() {
            return;
        }
        let code = e.keyCode();
        if code == 53 {
            v.finish(true);
            return;
        }
        let flags = (e.modifierFlags().bits() >> 17) & 15;
        if flags & 14 == 0 && down && e.r#type() == NSEventType::KeyDown {
            if let Some(text) = e.characters().map(|s| s.to_string()).filter(|s| {
                s.chars()
                    .any(|c| !c.is_ascii() && !(0xf700..=0xf8ff).contains(&(c as u32)))
            }) {
                output(&json!(["t", text]));
                return;
            }
        }
        if let Some(k) = panel_code(code) {
            output(&json!(["k", k, u8::from(down), flags]))
        }
    })
}
fn pointer(e: &NSEvent, button: Option<(u8, bool)>, scroll: bool) {
    use_view(|v| {
        if v.options.verify || !v.win.isKeyWindow() {
            return;
        }
        let point = e.locationInWindow();
        let box_ = v.button.frame();
        if point.x >= box_.origin.x - 20. && point.y >= box_.origin.y - 25. {
            v.reveal()
        }
        let area = v.frame.get();
        let mut held = v.buttons.get();
        if held == 0 && !area.contains_pt(point) {
            return;
        }
        let pos = |n: f64| (n.clamp(0., 1.) * 32766.).round() as u16;
        output(&json!([
            "m",
            pos((point.x - area.origin.x) / area.size.width),
            pos(1. - (point.y - area.origin.y) / area.size.height)
        ]));
        if let Some((code, down)) = button {
            if down {
                held |= 1 << code
            } else {
                held &= !(1 << code)
            }
            v.buttons.set(held);
            output(&json!(["b", code, u8::from(down)]))
        }
        if scroll {
            let scale = if e.hasPreciseScrollingDeltas() {
                3.
            } else {
                30.
            };
            let delta = |n: f64| (n * scale).round().clamp(-3600., 3600.) as i32;
            output(&json!([
                "w",
                delta(e.scrollingDeltaY()),
                delta(e.scrollingDeltaX())
            ]))
        }
    })
}
