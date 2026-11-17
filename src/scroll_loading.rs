//! A bottom trigger consumes one deliberate gesture per content revision.
#[derive(Default)]
pub struct BottomLatch {
    revision: Option<u64>,
    armed: bool,
    fired: bool,
}
impl BottomLatch {
    pub fn update(&mut self, revision: u64, bottom: bool, downward: bool, allowed: bool) -> bool {
        if self.revision != Some(revision) {
            self.revision = Some(revision);
            self.armed = false;
            self.fired = false;
        }
        if !allowed {
            self.armed = false;
            return false;
        }
        if downward {
            self.armed = true;
        }
        if bottom && self.armed && !self.fired {
            self.fired = true;
            self.armed = false;
            return true;
        }
        false
    }
}
