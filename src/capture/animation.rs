//! Shared frame-processing path for animated-image recording formats.

use std::time::{Duration, Instant};

use windows_capture::capture::{Context, GraphicsCaptureApiHandler};
use windows_capture::frame::Frame;
use windows_capture::graphics_capture_api::InternalCaptureControl;

use super::click_ripple::{ClickTracker, unpack_color};
use super::{HandlerError, RecordFormat, scale_pixels_nearest, scale_to_fit};

pub(super) trait AnimationEncoder: Send {
    fn write_frame(&mut self, rgba: &mut [u8]) -> Result<(), HandlerError>;
    fn finish(self: Box<Self>) -> Result<(), HandlerError>;
}

pub(super) fn create_encoder(
    format: RecordFormat,
    path: &str,
    width: u32,
    height: u32,
    fps: u32,
) -> Result<Box<dyn AnimationEncoder>, HandlerError> {
    match format {
        RecordFormat::Gif => Ok(Box::new(super::gif::GifEncoder::new(
            path, width, height, fps,
        )?)),
        RecordFormat::Mp4 => Err("MP4 is not an animated-image format".into()),
    }
}

pub(super) fn frame_interval(fps: u32) -> Duration {
    Duration::from_secs_f64(1.0 / fps.max(1) as f64)
}

pub(super) struct AnimationFlags {
    pub format: RecordFormat,
    pub crop: (u32, u32, u32, u32),
    pub path: String,
    pub fps: u32,
    pub max_width: u32,
    pub max_height: u32,
    pub show_click_ripple: bool,
    pub click_color_left: u32,
    pub click_color_right: u32,
    pub capture_origin: (i32, i32),
}

pub(super) struct AnimationHandler {
    encoder: Option<Box<dyn AnimationEncoder>>,
    crop: (u32, u32, u32, u32),
    width: u32,
    height: u32,
    out_width: u32,
    out_height: u32,
    last: Option<Instant>,
    interval: Duration,
    scratch: Vec<u8>,
    rgba: Vec<u8>,
    resized: Vec<u8>,
    click_tracker: Option<ClickTracker>,
    capture_origin: (i32, i32),
}

impl GraphicsCaptureApiHandler for AnimationHandler {
    type Flags = AnimationFlags;
    type Error = HandlerError;

    fn new(ctx: Context<Self::Flags>) -> Result<Self, Self::Error> {
        let flags = ctx.flags;
        let (x0, y0, x1, y1) = flags.crop;
        let (width, height) = (x1 - x0, y1 - y0);
        let (out_width, out_height) =
            scale_to_fit(width, height, flags.max_width, flags.max_height);
        let encoder = create_encoder(flags.format, &flags.path, out_width, out_height, flags.fps)?;

        Ok(Self {
            encoder: Some(encoder),
            crop: flags.crop,
            width,
            height,
            out_width,
            out_height,
            last: None,
            interval: frame_interval(flags.fps),
            scratch: Vec::new(),
            rgba: Vec::new(),
            resized: Vec::new(),
            click_tracker: flags.show_click_ripple.then(|| {
                ClickTracker::new(
                    unpack_color(flags.click_color_left),
                    unpack_color(flags.click_color_right),
                )
            }),
            capture_origin: flags.capture_origin,
        })
    }

    fn on_frame_arrived(
        &mut self,
        frame: &mut Frame,
        _capture_control: InternalCaptureControl,
    ) -> Result<(), Self::Error> {
        let now = Instant::now();
        if let Some(last) = self.last
            && now.duration_since(last) < self.interval
        {
            return Ok(());
        }

        let (x0, y0, x1, y1) = self.crop;
        let frame_buffer = frame.buffer_crop(x0, y0, x1, y1)?;
        let src = frame_buffer.as_nopadding_buffer(&mut self.scratch);
        self.rgba.clear();
        self.rgba.extend_from_slice(src);

        if let Some(tracker) = &mut self.click_tracker {
            tracker.poll();
            tracker.draw_onto(
                &mut self.rgba,
                self.width as i32,
                self.height as i32,
                self.capture_origin,
                false,
                false,
            );
        }

        let buffer = if self.out_width != self.width || self.out_height != self.height {
            let required = self.out_width as usize * self.out_height as usize * 4;
            if self.resized.len() != required {
                self.resized.resize(required, 0);
            }
            scale_pixels_nearest(
                &self.rgba,
                self.width as usize,
                self.height as usize,
                &mut self.resized,
                self.out_width as usize,
                self.out_height as usize,
            );
            &mut self.resized
        } else {
            &mut self.rgba
        };
        if let Some(encoder) = self.encoder.as_mut() {
            encoder.write_frame(buffer)?;
        }
        self.last = Some(now);
        Ok(())
    }

    fn on_closed(&mut self) -> Result<(), Self::Error> {
        if let Some(encoder) = self.encoder.take() {
            encoder.finish()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_interval_uses_the_requested_rate() {
        assert_eq!(frame_interval(20), Duration::from_millis(50));
        assert_eq!(frame_interval(25), Duration::from_millis(40));
    }

    #[test]
    fn frame_interval_guards_against_zero() {
        assert_eq!(frame_interval(0), Duration::from_secs(1));
    }
}
