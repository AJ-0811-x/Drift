//! The signs of the widgets, drawn as lines in a field of 18 by 18, so that they are sharp at every scale.
use crate::draw::Picture;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sign {
    Temperatures,
    Agents,
    Limit,
    Today,
    Music,
    Timer,
    Battery,
    Plus,
    Down,
    Cross,
    Check,
    Info,
    Play,
    Pause,
    Next,
    Back,
    Bolt,
}

enum Part {
    Line(&'static [[f32; 2]]),
    /// The middle, the radius, and from where to where in degrees: 0 is at the right, and they go round like a clock.
    Arc([f32; 2], f32, [f32; 2]),
    /// Left, top, width, height and how round.
    Frame([f32; 4], f32),
    /// A full shape through these corners.
    Full(&'static [[f32; 2]]),
}
use Part::*;

const ROUND: [f32; 2] = [0.0, 360.0];

impl Sign {
    fn parts(self) -> &'static [Part] {
        match self {
            Sign::Temperatures => &[Line(&[[7.0, 10.2], [7.0, 4.0]]), Arc([9.0, 4.0], 2.0, [180.0, 360.0]), Line(&[[11.0, 4.0], [11.0, 10.2]]), Arc([9.0, 13.2], 3.6, [-56.0, 236.0]), Line(&[[9.0, 7.0], [9.0, 12.6]])],
            Sign::Agents => &[Frame([2.0, 3.0, 14.0, 12.0], 2.5), Line(&[[5.5, 7.0], [7.7, 9.0], [5.5, 11.0]]), Line(&[[9.8, 11.5], [12.5, 11.5]])],
            Sign::Limit => &[Arc([9.0, 9.6], 7.0, [146.0, 394.0]), Line(&[[9.0, 10.5], [11.8, 7.1]])],
            Sign::Today => &[Frame([2.5, 3.5, 13.0, 12.0], 2.5), Line(&[[2.5, 7.5], [15.5, 7.5]]), Line(&[[6.0, 2.0], [6.0, 5.0]]), Line(&[[12.0, 2.0], [12.0, 5.0]])],
            Sign::Music => &[Line(&[[6.5, 13.5], [6.5, 4.0], [14.5, 2.5], [14.5, 12.0]]), Arc([4.7, 13.5], 1.8, ROUND), Arc([12.7, 12.0], 1.8, ROUND)],
            Sign::Timer => &[Arc([9.0, 10.0], 6.0, ROUND), Line(&[[9.0, 7.0], [9.0, 10.0], [11.0, 11.5]]), Line(&[[7.0, 1.8], [11.0, 1.8]])],
            Sign::Battery => &[Frame([1.5, 5.0, 13.0, 8.0], 2.0), Line(&[[16.8, 8.0], [16.8, 10.0]]), Line(&[[4.5, 8.0], [4.5, 10.0]]), Line(&[[7.0, 8.0], [7.0, 10.0]]), Line(&[[9.5, 8.0], [9.5, 10.0]])],
            Sign::Plus => &[Line(&[[9.0, 4.0], [9.0, 14.0]]), Line(&[[4.0, 9.0], [14.0, 9.0]])],
            Sign::Down => &[Line(&[[4.5, 7.0], [9.0, 11.5], [13.5, 7.0]])],
            Sign::Cross => &[Line(&[[5.0, 5.0], [13.0, 13.0]]), Line(&[[13.0, 5.0], [5.0, 13.0]])],
            Sign::Check => &[Line(&[[3.5, 9.5], [7.1, 13.0], [14.5, 5.0]])],
            Sign::Info => &[Arc([9.0, 9.0], 7.0, ROUND), Line(&[[9.0, 8.3], [9.0, 12.3]]), Line(&[[9.0, 5.6]])],
            Sign::Play => &[Full(&[[5.5, 3.0], [15.0, 9.0], [5.5, 15.0]])],
            Sign::Pause => &[Full(&[[5.0, 3.6], [7.7, 3.6], [7.7, 14.4], [5.0, 14.4]]), Full(&[[10.3, 3.6], [13.0, 3.6], [13.0, 14.4], [10.3, 14.4]])],
            Sign::Next => &[Full(&[[3.6, 3.6], [11.3, 9.0], [3.6, 14.4]]), Full(&[[12.6, 3.6], [14.2, 3.6], [14.2, 14.4], [12.6, 14.4]])],
            Sign::Back => &[Full(&[[14.4, 3.6], [14.4, 14.4], [6.7, 9.0]]), Full(&[[3.8, 3.6], [5.4, 3.6], [5.4, 14.4], [3.8, 14.4]])],
            Sign::Bolt => &[Full(&[[9.9, 1.8], [4.1, 10.4], [8.1, 10.4], [7.2, 16.2], [13.5, 7.2], [9.5, 7.2]])],
        }
    }

    /// `size` is its field in pixels; its left upper corner is `at`.
    pub fn draw(self, p: &mut Picture, at: [f32; 2], size: f32, colour: u32) {
        let (part, wide) = (size / 18.0, size / 18.0 * 1.5);
        let to = |[x, y]: [f32; 2]| [at[0] + x * part, at[1] + y * part];
        for one in self.parts() {
            match one {
                Line(points) => p.line(&points.iter().map(|q| to(*q)).collect::<Vec<_>>(), wide, colour),
                Arc(middle, radius, ends) => p.arc(to(*middle), [radius * part, wide], *ends, colour),
                Frame([x, y, w, h], r) => {
                    let ([l, t, e, b], r) = ([*x, *y, x + w, y + h], *r);
                    for line in [[[l + r, t], [e - r, t]], [[e, t + r], [e, b - r]], [[e - r, b], [l + r, b]], [[l, b - r], [l, t + r]]] {
                        p.line(&line.map(to), wide, colour);
                    }
                    for (middle, from) in [([e - r, t + r], 270.0), ([e - r, b - r], 0.0), ([l + r, b - r], 90.0), ([l + r, t + r], 180.0)] {
                        p.arc(to(middle), [r * part, wide], [from, from + 90.0], colour);
                    }
                }
                Full(points) => p.shape(&points.iter().map(|q| to(*q)).collect::<Vec<_>>(), colour),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sign_is_seen_and_stays_in_its_field() {
        use Sign::*;
        for sign in [Temperatures, Agents, Limit, Today, Music, Timer, Battery, Plus, Down, Cross, Check, Info, Play, Pause, Next, Back, Bolt] {
            for size in [14, 18, 27, 36] {
                let mut p = Picture::new(size + 8, size + 8);
                sign.draw(&mut p, [4.0, 4.0], size as f32, 0xffff_ffff);
                let on: Vec<i32> = (0..p.w * p.h).filter(|n| p.px[*n as usize] >> 24 > 128).collect();
                assert!(on.len() as i32 > size / 2, "{sign:?} {size}: {}", on.len());
                assert!(on.iter().all(|n| (4..size + 4).contains(&(n % p.w)) && (4..size + 4).contains(&(n / p.w))), "{sign:?} {size}");
            }
        }
    }
}
