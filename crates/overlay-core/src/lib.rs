pub mod anim;
pub mod assistant;
pub mod canvas;
pub mod capsule;
pub mod geom;
pub mod orb;

pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
