use gilrs::{Axis, Button, Gilrs};

#[derive(Default, Clone, Copy, Debug)]
pub struct PadFrame {
    pub lx: f32,
    pub ly: f32, // up = positive
    pub rx: f32,
    pub ry: f32,
    pub a_down: bool,
    pub a_pressed: bool,
    pub a_released: bool,
    pub b_pressed: bool,
    pub y_pressed: bool,
    pub start_pressed: bool,
    pub back_pressed: bool,
    pub lb_pressed: bool,
    pub rb_pressed: bool,
    pub connected: bool,
}

pub struct Gamepad {
    gilrs: Option<Gilrs>,
    prev: PadFrame,
}

fn dead(v: f32) -> f32 {
    if v.abs() < 0.12 {
        0.0
    } else {
        v
    }
}

impl Gamepad {
    pub fn new() -> Self {
        let gilrs = match Gilrs::new() {
            Ok(g) => Some(g),
            Err(e) => {
                eprintln!("[pad] ゲームパッドを初期化できません: {e}");
                None
            }
        };
        Gamepad { gilrs, prev: PadFrame::default() }
    }

    pub fn poll(&mut self) -> PadFrame {
        let Some(g) = self.gilrs.as_mut() else { return PadFrame::default() };
        while g.next_event().is_some() {}
        let mut f = PadFrame::default();
        if let Some((_, pad)) = g.gamepads().find(|(_, p)| p.is_connected()) {
            f.connected = true;
            f.lx = dead(pad.value(Axis::LeftStickX));
            f.ly = dead(pad.value(Axis::LeftStickY));
            f.rx = dead(pad.value(Axis::RightStickX));
            f.ry = dead(pad.value(Axis::RightStickY));
            f.a_down = pad.is_pressed(Button::South);
            let b = pad.is_pressed(Button::East);
            let y = pad.is_pressed(Button::North);
            let start = pad.is_pressed(Button::Start);
            let back = pad.is_pressed(Button::Select);
            let lb = pad.is_pressed(Button::LeftTrigger);
            let rb = pad.is_pressed(Button::RightTrigger);
            f.b_pressed = b && !self.prev_b();
            f.y_pressed = y && !self.prev_y();
            f.start_pressed = start && !self.prev_start();
            f.back_pressed = back && !self.prev_back();
            f.lb_pressed = lb && !self.prev_lb();
            f.rb_pressed = rb && !self.prev_rb();
            f.a_pressed = f.a_down && !self.prev.a_down;
            f.a_released = !f.a_down && self.prev.a_down;
            // remember raw levels for edge detection next frame
            self.prev = PadFrame {
                a_down: f.a_down,
                b_pressed: b,
                y_pressed: y,
                start_pressed: start,
                back_pressed: back,
                lb_pressed: lb,
                rb_pressed: rb,
                ..PadFrame::default()
            };
        } else {
            self.prev = PadFrame::default();
        }
        f
    }

    fn prev_b(&self) -> bool { self.prev.b_pressed }
    fn prev_y(&self) -> bool { self.prev.y_pressed }
    fn prev_start(&self) -> bool { self.prev.start_pressed }
    fn prev_back(&self) -> bool { self.prev.back_pressed }
    fn prev_lb(&self) -> bool { self.prev.lb_pressed }
    fn prev_rb(&self) -> bool { self.prev.rb_pressed }
}
