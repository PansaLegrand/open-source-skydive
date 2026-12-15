//! Bounded OS actions. The planner and the renderer never hold a permit.
use crate::{InputActuator, Rect, WindowInfo};
use skydive_controller::ActionPermit;

#[derive(Clone, Debug, PartialEq)]
pub enum SemanticOp {
    SelectRow {
        name: String,
        bounds: Rect,
        binding: u64,
    },
    Resize {
        width: u32,
    },
}
#[derive(Clone, Debug, PartialEq)]
pub struct SemanticAction {
    pub window: WindowInfo,
    pub op: SemanticOp,
}
pub struct SemanticDriver<F>(pub F);
impl<F: Fn() -> bool> InputActuator for SemanticDriver<F> {
    type Op = SemanticAction;
    type Receipt = Result<Option<u64>, &'static str>;
    fn execute(&mut self, permit: ActionPermit<Self::Op>) -> Self::Receipt {
        #[cfg(target_os = "macos")]
        {
            crate::macos::execute_semantic(permit, &self.0)
        }
        #[cfg(target_os = "windows")]
        {
            crate::windows::execute_semantic(permit, &self.0)
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            let _ = permit;
            Err("Native Assist is unavailable on this platform.")
        }
    }
}

pub fn row_target(window: &WindowInfo, name: &str) -> Result<(Rect, u64), &'static str> {
    #[cfg(target_os = "macos")]
    {
        crate::macos::row_target(window, name)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (window, name);
        Err("Row selection unavailable.")
    }
}
pub fn visible_rows(window: &WindowInfo) -> Result<Vec<(String, Rect)>, &'static str> {
    #[cfg(target_os = "macos")]
    {
        crate::macos::visible_rows(window)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = window;
        Err("Row lookup unavailable.")
    }
}
pub fn physical_input_age_ms() -> Option<u64> {
    #[cfg(target_os = "macos")]
    {
        crate::macos::physical_input_age_ms()
    }
    #[cfg(target_os = "windows")]
    {
        crate::windows::physical_input_age_ms()
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        None
    }
}
