//! Voice on a system other than Windows: not built yet (the speech engine in the voice pack is a Windows library). These stand-ins have
//! the same names as `voice` and `voicepack`, so the window code compiles unchanged. `voicepack::installed()` is always false, so the
//! Speak button never appears, and the Voice section of Settings is not shown on these systems: none of this runs.
#![allow(dead_code)]

pub mod voice {
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::AtomicU32;
    use std::sync::mpsc::{Receiver, channel};

    pub enum Say {
        Partial(String),
        Done(String),
        Failed(String),
    }

    pub enum Source {
        Mic,
        File(PathBuf),
    }

    pub struct Listener {
        pub rx: Receiver<Say>,
        pub level: Arc<AtomicU32>,
    }

    impl Listener {
        pub fn start(_src: Source, _notify: impl Fn() + Send + 'static) -> Listener {
            let (_tx, rx) = channel();
            Listener { rx, level: Arc::new(AtomicU32::new(0)) }
        }
        pub fn finish(&self) {}
    }
}

pub mod voicepack {
    use crate::download::Fail;

    pub fn installed() -> bool {
        false
    }
    pub fn total() -> u64 {
        0
    }
    pub fn install(_progress: impl FnMut(u64, u64, bool)) -> Result<(), Fail> {
        Err(Fail::Disk)
    }
    pub fn remove() {}
}
