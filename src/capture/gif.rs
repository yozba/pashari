//! GIF frame encoder for the shared animated-image recording path.

use std::fs::File;
use std::io::BufWriter;

use super::HandlerError;
use super::animation::AnimationEncoder;

const GIF_SPEED: i32 = 30;

struct GifDelay {
    fps: u32,
    remainder: u32,
}

impl GifDelay {
    fn new(fps: u32) -> Self {
        Self {
            fps: fps.clamp(1, 100),
            remainder: 0,
        }
    }

    fn next_centiseconds(&mut self) -> u16 {
        self.remainder += 100;
        let delay = self.remainder / self.fps;
        self.remainder %= self.fps;
        delay.max(1) as u16
    }
}

pub(super) struct GifEncoder {
    encoder: Option<gif::Encoder<BufWriter<File>>>,
    width: u16,
    height: u16,
    delay: GifDelay,
}

impl GifEncoder {
    pub(super) fn new(path: &str, width: u32, height: u32, fps: u32) -> Result<Self, HandlerError> {
        let width = u16::try_from(width).map_err(|_| "GIF width exceeds 65535 pixels")?;
        let height = u16::try_from(height).map_err(|_| "GIF height exceeds 65535 pixels")?;
        let file = File::create(path)?;
        let mut encoder = gif::Encoder::new(BufWriter::new(file), width, height, &[])?;
        encoder.set_repeat(gif::Repeat::Infinite)?;
        Ok(Self {
            encoder: Some(encoder),
            width,
            height,
            delay: GifDelay::new(fps),
        })
    }
}

impl AnimationEncoder for GifEncoder {
    fn write_frame(&mut self, rgba: &mut [u8]) -> Result<(), HandlerError> {
        let mut frame = gif::Frame::from_rgba_speed(self.width, self.height, rgba, GIF_SPEED);
        frame.delay = self.delay.next_centiseconds();
        if let Some(encoder) = self.encoder.as_mut() {
            encoder.write_frame(&frame)?;
        }
        Ok(())
    }

    fn finish(mut self: Box<Self>) -> Result<(), HandlerError> {
        self.encoder.take();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delay_is_exact_for_rates_that_divide_one_hundred() {
        let mut timing = GifDelay::new(20);
        let delays = std::array::from_fn::<_, 4, _>(|_| timing.next_centiseconds());
        assert_eq!(delays, [5, 5, 5, 5]);
    }

    #[test]
    fn delay_distributes_rounding_error_across_frames() {
        let mut timing = GifDelay::new(15);
        let delays = [
            timing.next_centiseconds(),
            timing.next_centiseconds(),
            timing.next_centiseconds(),
        ];
        assert_eq!(delays, [6, 7, 7]);
        assert_eq!(delays.into_iter().sum::<u16>(), 20);
    }

    #[test]
    fn delay_clamps_to_the_gif_timebase() {
        let mut timing = GifDelay::new(200);
        assert_eq!(timing.next_centiseconds(), 1);
    }
}
