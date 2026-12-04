pub mod dual;
pub mod engine;
pub mod ops;

pub use dual::{extract_tangent, next_tag, Dual};
pub use engine::{attach_ad, run_with_ad, run_with_ad_and_inputs, AdEngine};