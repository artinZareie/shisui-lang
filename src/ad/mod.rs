pub mod dual;
pub mod engine;
pub mod ops;
pub mod simplify;
pub mod symbolic;

pub use dual::{extract_tangent, next_tag, Dual};
pub use engine::{
    attach_ad, run_with_ad, run_with_ad_and_inputs, run_with_ad_mode,
    run_with_ad_mode_and_inputs, AdEngine,
};
pub use symbolic::{synthesize_symbolic_derivatives, AdMode};
