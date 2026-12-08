//! Which GPU backends this build carries, chosen at compile time by the `nvidia` or `amd` feature.
//!
//! - `nvidia`: whisper.cpp on CUDA, Kokoro on ONNX Runtime's CUDA provider.
//! - `amd`: whisper.cpp on Vulkan, Kokoro on ONNX Runtime's DirectML provider.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gpu {
    Nvidia,
    Amd,
}

#[cfg(feature = "nvidia")]
pub const GPU: Gpu = Gpu::Nvidia;
#[cfg(feature = "amd")]
pub const GPU: Gpu = Gpu::Amd;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flavor_matches_the_feature() {
        #[cfg(feature = "nvidia")]
        assert_eq!(GPU, Gpu::Nvidia);
        #[cfg(feature = "amd")]
        assert_eq!(GPU, Gpu::Amd);
    }
}
