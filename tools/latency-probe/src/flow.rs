//! Data-flow direction of an audio endpoint.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    Capture,
    Render,
}

impl Flow {
    pub fn label(self) -> &'static str {
        match self {
            Flow::Capture => "capture",
            Flow::Render => "render",
        }
    }
}
