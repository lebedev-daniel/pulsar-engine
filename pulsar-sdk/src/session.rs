use std::time::Duration;

use pulsar_api::FrameInfo;

pub(crate) struct FrameTiming {
    frame_index: u64,
    elapsed: Duration,
    delta: Duration,
}

impl From<FrameInfo> for FrameTiming {
    fn from(frame: FrameInfo) -> Self {
        Self {
            frame_index: frame.frame_index,
            elapsed: Duration::from_nanos(frame.elapsed_ns),
            delta: Duration::from_nanos(frame.delta_ns),
        }
    }
}

pub(crate) struct InvalidFrameTiming;

pub(crate) struct ModuleSession {
    last_frame: Option<FrameTiming>,
}

impl ModuleSession {
    pub(crate) fn new() -> Self {
        Self { last_frame: None }
    }

    pub(crate) fn run_frame(&mut self, frame: FrameTiming) -> Result<(), InvalidFrameTiming> {
        let valid = match &self.last_frame {
            None => frame.frame_index == 0 && frame.delta.is_zero(),
            Some(previous) => {
                previous.frame_index.checked_add(1) == Some(frame.frame_index)
                    && frame.elapsed.checked_sub(previous.elapsed) == Some(frame.delta)
            }
        };
        if !valid {
            return Err(InvalidFrameTiming);
        }

        self.last_frame = Some(frame);
        Ok(())
    }
}
