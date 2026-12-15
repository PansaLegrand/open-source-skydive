//! Bounded OS actions. The planner and the renderer never hold a permit.
use crate::{InputActuator, Rect, WindowInfo};
use skydive_controller::ActionPermit;

#[derive(Clone, Debug, PartialEq)]
pub enum SemanticOp {
    SelectRow { name: String, bounds: Rect },
    Resize { width: u32 },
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
        #[cfg(not(target_os = "macos"))]
        {
            let _ = permit;
            Err("Native Assist is only available on macOS.")
        }
    }
}

pub fn row_target(window: &WindowInfo, name: &str) -> Result<Rect, &'static str> {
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
pub fn row_name_at(window: &WindowInfo, index: usize) -> Result<String, &'static str> {
    #[cfg(target_os = "macos")]
    {
        crate::macos::row_name_at(window, index)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (window, index);
        Err("Row lookup unavailable.")
    }
}
pub fn physical_input_age_ms() -> Option<u64> {
    #[cfg(target_os = "macos")]
    {
        crate::macos::physical_input_age_ms()
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}
