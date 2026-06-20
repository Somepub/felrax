// Map events queue types - controllers push events here, egui tick drains them.
// The ControllerEvent and CameraEvent enums are defined in map/controller/mod.rs.
pub use crate::map::controller::CameraEvent;
pub use crate::map::controller::ControllerEvent;
