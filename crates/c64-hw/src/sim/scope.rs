//! Oscilloscope (roadmap step 4): what a probe on a pin shows over time.
//!
//! Digital nets show what the machine really did: the last frame of bus
//! cycles and the last changes of the port and interrupt lines
//! (`machine/trace.rs`). Rails are flat (a bridge output shows its 100 Hz
//! ripple), 9 V AC is a 50 Hz sine, clocks run at their real frequency, the
//! video pins draw the picture on the TV line by line, a floating input sits
//! near 1.4 V with noise. The scope triggers on a falling edge of the probed
//! net, or of another one, so that two channels keep their phase.

use super::signals::{SID_CAP_BIAS, XTAL_BIAS};
use super::*;
use crate::machine::{CYCLES_PER_LINE, Edges, FRAME_H, FRAME_W, LINES_PER_FRAME, Level, VicBus};

/// PAL CPU clock on 250469 (Hz); all times below are in its cycles.
const PHI_HZ: f64 = 985_248.0;
/// Clocks per CPU cycle: 7.88 MHz dot clock, 17.73 MHz crystal, and the
/// 4.43 MHz colour carrier.
const DOT_PER_CYCLE: f64 = 8.0;
const CRYSTAL_PER_CYCLE: f64 = 18.0;
const CARRIER_PER_CYCLE: f64 = 4.5;
const MAINS_PER_CYCLE: f64 = MAINS_HZ as f64 / PHI_HZ;
/// Cycles of a line the VIC-II's own edges are worked out for without a CPU.
const IDLE_CYCLES: u64 = CYCLES_PER_LINE * LINES_PER_FRAME;
/// Part of the screen in front of the trigger.
const PRE_TRIGGER: f64 = 0.1;

/// One screen column of the trace: lowest and highest voltage seen in it.
pub type ScopeColumn = (f32, f32);

/// Voltage as a function of time (CPU cycles).
type Wave = Box<dyn Fn(f64) -> f32>;

enum Signal {
    /// Levels from the machine's memory, with the voltage of a high. The
    /// memory of a bus line is one frame long and repeats.
    Digital {
        edges: Edges,
        high: f32,
        repeats: bool,
    },
    /// The power-on reset: a level for each moment, and when it changed.
    Once(Wave, f64),
    /// A formula, with its frequency per cycle where it has one.
    Analog(Wave, Option<f64>),
}

impl Simulation {
    /// Trace of the voltage on a pin over `window_s` seconds in `columns`
    /// columns, each the (min, max) seen during its time slice, like the
    /// envelope a real scope draws when the signal is faster than the
    /// timebase. Black probe on GND.
    pub fn scope(
        &self,
        designator: &str,
        pin: u8,
        window_s: f64,
        columns: usize,
    ) -> Result<Vec<ScopeColumn>, MeasureError> {
        self.scope_triggered((designator, pin), designator, pin, window_s, columns)
    }

    /// Like [`Simulation::scope`], triggered by another pin: both channels
    /// of the scope show the same moment.
    pub fn scope_triggered(
        &self,
        trigger: (&str, u8),
        designator: &str,
        pin: u8,
        window_s: f64,
        columns: usize,
    ) -> Result<Vec<ScopeColumn>, MeasureError> {
        let window = window_s * PHI_HZ;
        let dt = window / columns.max(1) as f64;
        let signal = self.signal(designator, pin)?;
        let start = if trigger == (designator, pin) {
            signal.start(window, self.now())
        } else {
            self.signal(trigger.0, trigger.1)?.start(window, self.now())
        };
        let on = self.power_on_at();
        Ok((0..columns)
            .map(|i| {
                let t = start + i as f64 * dt;
                if t < on {
                    return (0.0, 0.0);
                }
                signal.range(t, t + dt)
            })
            .collect())
    }

    /// Time of the machine in cycles.
    fn now(&self) -> f64 {
        self.machine
            .as_ref()
            .map_or(self.on_cycles as f64, |m| m.cycles() as f64)
    }

    /// When the power came on, on the same clock.
    fn power_on_at(&self) -> f64 {
        self.now() - self.on_cycles as f64
    }

    /// The nets of the power-on reset chain as they went since power-on.
    fn reset_signal(&self, net: &str) -> Option<Signal> {
        let on = self.power_on_at();
        if self.reset_cycles() == Some(0) {
            return None; // not on this board
        }
        let release = self.reset_cycles().map(|c| on + c as f64);
        let (before, after) = match net {
            "RESET_RC" => {
                let (end, tau) = self.rc_curve(net)?;
                let wave = move |t: f64| {
                    let s = ((t - on) / PHI_HZ).max(0.0) as f32;
                    if tau > 0.0 {
                        end * (1.0 - (-s / tau).exp())
                    } else {
                        end
                    }
                };
                return Some(Signal::Once(Box::new(wave), release.unwrap_or(on)));
            }
            "RESET" | "EXTRES" => (self.reset_level_if(false), self.reset_level_if(true)),
            "RESET_N" => (self.schmitt_if(false), self.schmitt_if(true)),
            _ => return None,
        };
        let high = self.logic_high();
        let volts = move |l: LogicLevel, t: f64| match l {
            LogicLevel::Low => LOGIC_LOW,
            LogicLevel::High => high,
            _ => floating(t),
        };
        let wave = move |t: f64| {
            let charged = release.is_some_and(|r| t >= r);
            volts(if charged { after } else { before }, t)
        };
        Some(Signal::Once(Box::new(wave), release.unwrap_or(on)))
    }

    fn logic_high(&self) -> f32 {
        (self.rail("+5V") - 0.3).max(0.0)
    }

    /// The recorded edges of a pulsing digital net.
    fn net_edges(&self, net: &str) -> Option<Edges> {
        // Nets that are the same wire, or a buffered copy.
        let (source, invert) = match net {
            "CASRAM_D" => ("CASRAM", false),
            "RDY" => ("BA", false),
            "CPU_AEC" => ("AEC", false),
            "LP" => ("CIA1_PB4", false),
            "RESTORE" | "NMI_DRV" => ("RESTORE_RC", true),
            "VA6" => ("MA6", false),
            "VA7" => ("MA7", false),
            n => (n, false),
        };
        let edges = match &self.machine {
            Some(m) => m.edges(source),
            None => VicBus::default().edges(source, 0..IDLE_CYCLES),
        }?;
        Some(if invert {
            edges
                .into_iter()
                .map(|(t, l)| {
                    let l = match l {
                        Level::Low => Level::High,
                        Level::High => Level::Low,
                        Level::Float => Level::Float,
                    };
                    (t, l)
                })
                .collect()
        } else {
            edges
        })
    }

    /// Share of the time a pulsing net is high, as a meter averages it.
    /// Only for the slow lines and selects; `None` = not recorded.
    pub(super) fn high_share(&self, net: &str) -> Option<f32> {
        if is_bus_line(net) || data_bit(net).is_some() {
            return None;
        }
        let edges = self.net_edges(net)?;
        let end = self.now().max(edges.last()?.0);
        let total = end - edges.first()?.0;
        if total <= 0.0 {
            return None;
        }
        let high: f64 = edges
            .iter()
            .enumerate()
            .filter(|(_, (_, l))| *l == Level::High)
            .map(|(i, (t, _))| edges.get(i + 1).map_or(end, |n| n.0) - t)
            .sum();
        Some((high / total) as f32)
    }

    /// What is on the pin.
    fn signal(&self, designator: &str, pin: u8) -> Result<Signal, MeasureError> {
        let net = self.resolve_pin(designator, pin)?;
        let net = net.as_str();
        let flat = |v: f32| Signal::Analog(Box::new(move |_| v), None);
        if !self.powered {
            return Ok(flat(0.0));
        }
        let kind = self.board.net(net).map(|n| n.kind);
        Ok(match kind {
            Some(NetKind::Gnd) => flat(0.0),
            Some(NetKind::Ac) => {
                let peak = self.rail(net) * std::f32::consts::SQRT_2;
                Signal::Analog(
                    Box::new(move |t| peak * turn(t, MAINS_PER_CYCLE)),
                    Some(MAINS_PER_CYCLE),
                )
            }
            Some(NetKind::Dc) => {
                let v = self.measure_dc(designator, pin)?;
                let pp = self.bridge_ripple_pp(net, v);
                let hundred = 2.0 * MAINS_PER_CYCLE;
                // Full-wave: recharge 100 times a second, linear discharge.
                Signal::Analog(
                    Box::new(move |t| v + pp * (0.5 - (t * hundred).fract() as f32)),
                    Some(hundred),
                )
            }
            _ => {
                if let Some(s) = self.reset_signal(net) {
                    return Ok(s);
                }
                let level = self.net_level(net);
                if level != LogicLevel::Low {
                    if let Some(s) = self.analog_signal(net, designator, pin)? {
                        return Ok(s);
                    }
                }
                let high = self.logic_high();
                match level {
                    LogicLevel::Low if net.starts_with("POT_") => flat(0.05),
                    LogicLevel::Low => flat(LOGIC_LOW),
                    LogicLevel::High => flat(high),
                    LogicLevel::Floating => Signal::Analog(Box::new(floating), None),
                    LogicLevel::Pulsing => match clock_rate(net) {
                        Some(f) => Signal::Analog(square(f, LOGIC_LOW, high), Some(f)),
                        None => match self.net_edges(net) {
                            Some(edges) => Signal::Digital {
                                edges,
                                high,
                                repeats: self.machine.as_ref().is_none_or(|m| !m.is_line(net)),
                            },
                            // One random bit per CPU cycle.
                            None => Signal::Analog(
                                Box::new(move |t| {
                                    if noise(t.floor()) > 0.0 {
                                        high
                                    } else {
                                        LOGIC_LOW
                                    }
                                }),
                                None,
                            ),
                        },
                    },
                }
            }
        })
    }

    /// Pins that carry no logic levels: sound, video, crystal, mains clock.
    fn analog_signal(
        &self,
        net: &str,
        designator: &str,
        pin: u8,
    ) -> Result<Option<Signal>, MeasureError> {
        let bias = self.measure_dc(designator, pin)?;
        let pulsing = self.net_level(net) == LogicLevel::Pulsing;
        Ok(Some(match net {
            // The SID's real output of the last 100 ms on its DC bias.
            "AUDIO" | "Q3_BASE" | "AUD_OUT" if pulsing => self.sound(bias, 2.0),
            // The output side of the filter's integrators swings a little.
            "SID_CAP1B" | "SID_CAP2B" if self.works(ComponentKind::Sid) => {
                self.sound(SID_CAP_BIAS, 0.5)
            }
            n if n.starts_with("SID_") && self.works(ComponentKind::Sid) => {
                Signal::Analog(Box::new(move |_| bias), None)
            }
            "XTAL_1" | "XTAL_2" if pulsing => {
                // Opposite ends of the crystal.
                let swing = if net == "XTAL_1" { 1.0 } else { -1.0 };
                Signal::Analog(
                    Box::new(move |t| XTAL_BIAS + swing * turn(t, CRYSTAL_PER_CYCLE)),
                    Some(CRYSTAL_PER_CYCLE),
                )
            }
            "TOD_IN" if pulsing => {
                // Clipped by CR6: 3 V one way, a diode drop the other.
                let peak = self.rail("9VAC") * std::f32::consts::SQRT_2;
                let top = self.rail("TOD_IN").max(LS14_VT_PLUS);
                Signal::Analog(
                    Box::new(move |t| (peak * turn(t, MAINS_PER_CYCLE)).clamp(-DIODE_DROP, top)),
                    Some(MAINS_PER_CYCLE),
                )
            }
            "TOD" if pulsing => Signal::Analog(
                square(MAINS_PER_CYCLE, self.logic_high(), LOGIC_LOW),
                Some(MAINS_PER_CYCLE),
            ),
            "VIC_LUM" | "VIC_COLOR" if pulsing => self.video(net),
            n if pulsing && self.video_point(n).is_some() => self.video(net),
            _ => return Ok(None),
        }))
    }

    fn sound(&self, bias: f32, gain: f32) -> Signal {
        let rec = self
            .machine
            .as_ref()
            .map(Machine::recent_audio)
            .unwrap_or_default();
        let per_cycle = f64::from(crate::machine::AUDIO_RATE) / PHI_HZ;
        Signal::Analog(
            Box::new(move |t| {
                if rec.is_empty() {
                    return bias;
                }
                bias + gain * rec[(t * per_cycle) as usize % rec.len()]
            }),
            None,
        )
    }

    /// The video pins, from the picture on the TV. Levels are estimates: a
    /// sync tip, black above it and white on top on the VIC-II's own pin,
    /// 1 V video behind the modulator.
    fn video(&self, net: &str) -> Signal {
        let frame = self.machine.as_ref().map(Machine::frame);
        let (sync, black, white) = match net {
            "VIC_LUM" | "MOD_LUM_E" | "MOD_LUM_F" => (0.6, 1.1, 2.6),
            "MOD_LUM_B" => (1.25, 1.75, 3.25),
            _ => (0.0, 0.3, 1.0),
        };
        let bias = self.analog_volts(net).unwrap_or(0.0);
        let (picture_there, colour_there) = self.tv_gets();
        let (luma, chroma, chroma_bias) = match net {
            "VIC_COLOR" | "MOD_COL_A" | "MOD_COL_B" | "MOD_COL_E" => (false, 0.5, bias),
            "COLOR_OUT" => (false, 0.3, bias),
            "COMP_OUT" => (picture_there, if colour_there { 0.3 } else { 0.0 }, bias),
            _ => (true, 0.0, 0.0),
        };
        Signal::Analog(
            Box::new(move |t| {
                let line = (t / CYCLES_PER_LINE as f64) as u64 % LINES_PER_FRAME;
                let x = t % CYCLES_PER_LINE as f64;
                let picture = frame.as_ref().and_then(|f| pixel(f, line, x));
                let y = if !luma {
                    chroma_bias
                } else if x < SYNC_CYCLES || (VSYNC_LINES.contains(&line) && x < 58.0) {
                    sync
                } else {
                    let l = picture.map_or(0.0, |p| p.0);
                    black + (white - black) * l
                };
                let c = if BURST.contains(&x) {
                    0.4
                } else {
                    picture.map_or(0.0, |p| p.1)
                };
                y + chroma * c * turn(t, CARRIER_PER_CYCLE)
            }),
            None,
        )
    }

    /// Peak-to-peak ripple on the output of a bridge rectifier: the
    /// difference between the rectified peak and the average, twice.
    fn bridge_ripple_pp(&self, net: &str, avg: f32) -> f32 {
        let Some(bridge) = self
            .board
            .components_of(ComponentKind::BridgeRectifier)
            .find(|c| c.pin_named("+").is_some_and(|p| p.net == net))
        else {
            return 0.0;
        };
        let vac = bridge
            .pins
            .iter()
            .find(|p| {
                self.board
                    .net(&p.net)
                    .is_some_and(|n| n.kind == NetKind::Ac)
            })
            .map_or(0.0, |p| self.rail(&p.net));
        let peak = vac * std::f32::consts::SQRT_2 - 2.0 * DIODE_DROP;
        (2.0 * (peak - avg)).clamp(0.0, peak.max(0.0))
    }
}

impl Signal {
    /// Where the screen begins so that the trigger sits a little inside it.
    /// `now` = the present, nothing after it is known.
    fn start(&self, window: f64, now: f64) -> f64 {
        let latest = now - window * (1.0 - PRE_TRIGGER);
        match self {
            Signal::Digital { edges, .. } => {
                let fell = |w: &[(f64, Level)]| w[0].1 != Level::Low && w[1].1 == Level::Low;
                let mut falls = edges.windows(2).filter(|w| fell(w)).map(|w| w[1].0);
                // The last complete screen, else the oldest there is.
                let edge = falls
                    .clone()
                    .rfind(|t| *t <= latest)
                    .or_else(|| falls.next());
                edge.unwrap_or(latest) - window * PRE_TRIGGER
            }
            // Like a single shot: with a slow timebase the last power-on
            // stays on the screen, once it is complete.
            Signal::Once(_, at) if window >= SINGLE_SHOT_S * PHI_HZ => {
                (at - 0.4 * window).min(now - window)
            }
            Signal::Once(..) => now - window,
            // On a start of a period: the picture stands still.
            Signal::Analog(_, Some(f)) => (latest.max(0.0) * f).floor() / f,
            // Sound and video: on a line of the frame with text in it.
            Signal::Analog(_, None) => {
                let frame = IDLE_CYCLES as f64;
                (latest.max(0.0) / frame).floor() * frame + TEXT_LINE
            }
        }
    }

    /// Lowest and highest voltage between two times.
    fn range(&self, from: f64, to: f64) -> ScopeColumn {
        let mut lo = f32::INFINITY;
        let mut hi = f32::NEG_INFINITY;
        let mut see = |v: f32| {
            lo = lo.min(v);
            hi = hi.max(v);
        };
        match self {
            Signal::Digital {
                edges,
                high,
                repeats,
            } => {
                let first = edges.first().map_or(0.0, |e| e.0);
                let frame = IDLE_CYCLES as f64;
                let shift = if *repeats {
                    ((from - first) / frame).floor() * frame
                } else {
                    0.0
                };
                // Before the memory begins: its first level.
                let from = (from - shift).max(first);
                let to = (to - shift).max(from);
                let i = edges.partition_point(|(t, _)| *t <= from);
                let mut k = i.saturating_sub(1);
                // Stop as soon as both levels were seen.
                let (mut low_seen, mut high_seen) = (false, false);
                while let Some((t, l)) = edges.get(k) {
                    if (k >= i && *t >= to) || (low_seen && high_seen) {
                        break;
                    }
                    match l {
                        Level::Low => {
                            low_seen = true;
                            see(LOGIC_LOW);
                        }
                        Level::High => {
                            high_seen = true;
                            see(*high);
                        }
                        Level::Float => see(floating(from + k as f64)),
                    }
                    k += 1;
                }
            }
            Signal::Once(wave, _) => {
                see(wave(from));
                see(wave(to));
            }
            Signal::Analog(wave, f) => {
                // Enough samples to meet every period in the slice.
                let periods = f.unwrap_or(1.0) * (to - from);
                let sub = if periods >= 1.0 { 32 } else { 12 };
                for k in 0..=sub {
                    see(wave(from + (to - from) * f64::from(k) / f64::from(sub)));
                }
            }
        }
        (lo, hi)
    }
}

const LOGIC_LOW: f32 = 0.1;
/// Screens at least this long (seconds) keep the last power-on.
const SINGLE_SHOT_S: f64 = 0.5;

/// Start of raster line 60, the second row of text, in cycles.
const TEXT_LINE: f64 = 60.0 * CYCLES_PER_LINE as f64;

/// Horizontal sync (4.7 us), the colour burst after it, and the lines of
/// the vertical sync, in the VIC-II's line count.
const SYNC_CYCLES: f64 = 4.6;
const BURST: std::ops::Range<f64> = 5.5..7.8;
const VSYNC_LINES: std::ops::Range<u64> = 300..303;
/// Where the picture of [`Frame`] sits: its first raster line, and the cycle
/// of its left edge in a line that starts with the sync.
const FIRST_LINE: u64 = 15;
const PICTURE_X: f64 = 11.0;

/// Brightness and saturation (0-1) of the picture at a raster line and a
/// cycle of the line; `None` in the blanking.
fn pixel(f: &Frame, line: u64, x: f64) -> Option<(f32, f32)> {
    let row = line.checked_sub(FIRST_LINE)? as usize;
    let col = ((x - PICTURE_X) * 8.0).floor();
    if row >= FRAME_H || col < 0.0 || col >= FRAME_W as f64 {
        return None;
    }
    let i = (row * FRAME_W + col as usize) * 4;
    let [r, g, b] = [0, 1, 2].map(|k| f32::from(f.rgba[i + k]) / 255.0);
    let sat = r.max(g).max(b) - r.min(g).min(b);
    Some((0.3 * r + 0.59 * g + 0.11 * b, sat))
}

/// Sine with `f` periods per cycle.
fn turn(t: f64, f: f64) -> f32 {
    (std::f64::consts::TAU * (t * f).fract()).sin() as f32
}

fn square(f: f64, first: f32, second: f32) -> Wave {
    Box::new(move |t| if (t * f).fract() < 0.5 { first } else { second })
}

fn floating(t: f64) -> f32 {
    1.42 + 0.08 * noise(t * 7.0)
}

/// Clocks: periods per CPU cycle.
fn clock_rate(net: &str) -> Option<f64> {
    match net {
        "PHI0" | "PHI2" => Some(1.0),
        "DOTCLK" => Some(DOT_PER_CYCLE),
        "COLORCLK" => Some(CRYSTAL_PER_CYCLE),
        _ => None,
    }
}

/// Deterministic noise in -1..1 for a time point (hash, no state).
fn noise(x: f64) -> f32 {
    let mut h = (x as i64 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    h ^= h >> 29;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 32;
    (h as u32 as f32 / u32::MAX as f32) * 2.0 - 1.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtin;

    fn on(faults: Vec<Fault>) -> Simulation {
        let mut s = Simulation::new(builtin::board("250469").unwrap(), faults);
        s.set_power(true);
        s.settle();
        s
    }

    fn span(tr: &[ScopeColumn]) -> (f32, f32) {
        tr.iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), (lo, hi)| {
                (a.min(*lo), b.max(*hi))
            })
    }

    #[test]
    fn clock_ac_and_rails() {
        let s = on(vec![]);
        let pin = |net: &str| {
            s.board
                .components
                .iter()
                .find_map(|c| {
                    c.pins
                        .iter()
                        .find(|p| p.net == net)
                        .map(|p| (c.designator.clone(), p.number))
                })
                .unwrap()
        };
        // PHI0 at 1 us/div (10 us window): about 10 periods, full swing.
        let (d, p) = pin("PHI0");
        let tr = s.scope(&d, p, 10e-6, 400).unwrap();
        let (lo, hi) = span(&tr);
        assert!(lo < 0.5 && hi > 4.5);
        let rising = tr
            .windows(2)
            .filter(|w| w[0].1 < 2.5 && w[1].1 > 2.5)
            .count();
        assert!((9..=11).contains(&rising), "{rising} periods");
        // 9 V AC: a sine of about 13.6 V peak.
        let (d, p) = pin("9VAC_CN");
        let (lo, hi) = span(&s.scope(&d, p, 40e-3, 400).unwrap());
        assert!(hi > 12.0 && lo < -12.0, "{lo}..{hi}");
        // +5 V: flat.
        let (d, p) = pin("+5V");
        let (lo, hi) = span(&s.scope(&d, p, 40e-3, 400).unwrap());
        assert!(hi - lo < 0.01 && lo > 4.8);
    }

    #[test]
    fn dried_filter_cap_shows_more_ripple() {
        let ripple = |faults| {
            let s = on(faults);
            let (lo, hi) = span(&s.scope("C63", 1, 40e-3, 400).unwrap());
            hi - lo
        };
        let good = ripple(vec![]);
        let dried = ripple(vec![Fault::Dried {
            component: "C63".into(),
            remaining: 0.2,
        }]);
        assert!(dried > good * 2.0, "{good} -> {dried}");
    }

    #[test]
    fn sid_output_shows_the_sound_test() {
        let mut s = Simulation::new(builtin::board("250469").unwrap(), vec![]);
        s.insert_cartridge(crate::machine::Cartridge::diagnostic())
            .unwrap();
        s.set_power(true);
        s.run(265 * crate::machine::CYCLES_PER_FRAME);
        let (lo, hi) = span(&s.scope("U9", 27, 10e-3, 200).unwrap());
        assert!(hi - lo > 0.3, "{lo}..{hi}");
    }

    /// Pins the board leaves open: a probe there sees noise on a real C64
    /// too.
    fn is_open_pin(net: &str) -> bool {
        net.starts_with("NC_") && !matches!(net, "NC_U3_3" | "NC_U23_4" | "NC_U23_8" | "NC_U23_12")
    }

    #[test]
    fn every_chip_pin_is_on_the_board() {
        let b = builtin::board("250469").unwrap();
        for c in b.components.iter().filter(|c| is_chip(c.kind)) {
            let legs = match c.kind {
                ComponentKind::Pla => 64,
                ComponentKind::Cpu | ComponentKind::Vic | ComponentKind::Cia => 40,
                ComponentKind::RomKernal | ComponentKind::Sid => 28,
                ComponentKind::RomChar => 24,
                ComponentKind::Dram => 18,
                ComponentKind::Oscillator => 16,
                _ => 14,
            };
            let mut pins: Vec<u8> = c.pins.iter().map(|p| p.number).collect();
            pins.sort_unstable();
            assert_eq!(pins, (1..=legs).collect::<Vec<_>>(), "{}", c.designator);
        }
    }

    #[test]
    fn every_connected_pin_shows_something_on_a_healthy_board() {
        let mut s = on(vec![]);
        s.lid_off = true;
        // Past what only happens during the start.
        s.settle();
        s.settle();
        for c in &s.board.components {
            for p in c.pins.iter().filter(|p| !is_open_pin(&p.net)) {
                let at = format!("{} pin {} {} ({})", c.designator, p.number, p.name, p.net);
                let l = s.probe_logic(&c.designator, p.number).unwrap();
                let ac = s.board.net(&p.net).is_some_and(|n| n.kind == NetKind::Ac);
                // Nothing plays a sound here.
                let sound = matches!(p.net.as_str(), "AUDIO" | "Q3_BASE" | "AUD_OUT");
                assert!(l != LogicLevel::Floating || ac, "{at} floats");
                let tr = s.scope(&c.designator, p.number, 40e-3, 400).unwrap();
                assert!(
                    tr.iter().all(|(a, b)| a.is_finite() && b.is_finite()),
                    "{at}"
                );
                let (lo, hi) = span(&tr);
                if l == LogicLevel::Pulsing && !sound {
                    assert!(
                        hi - lo > 0.05,
                        "{at} pulses but the scope is flat: {lo}..{hi}"
                    );
                }
            }
        }
    }

    #[test]
    fn no_pin_goes_blank_whatever_chip_is_dead() {
        let b = builtin::board("250469").unwrap();
        for dead in b.components.iter().filter(|c| is_chip(c.kind)) {
            let s = on(vec![Fault::Dead {
                component: dead.designator.clone(),
            }]);
            for c in s.board.components.iter().filter(|c| is_chip(c.kind)) {
                for p in &c.pins {
                    let tr = s.scope(&c.designator, p.number, 1e-3, 100).unwrap();
                    assert!(
                        tr.iter().all(|(a, b)| a.is_finite() && b.is_finite()),
                        "{} dead, {} pin {}",
                        dead.designator,
                        c.designator,
                        p.number
                    );
                }
            }
        }
    }

    fn falls(tr: &[ScopeColumn]) -> usize {
        tr.windows(2)
            .filter(|w| w[0].0 > 2.5 && w[1].0 < 2.5)
            .count()
    }

    #[test]
    fn dram_strobes_and_vic_timing() {
        let s = on(vec![]);
        // Two /RAS pulses per cycle: 20 in 10 cycles.
        let n = falls(&s.scope("U10", 5, 10.0 / PHI_HZ, 2000).unwrap());
        assert!((19..=21).contains(&n), "{n}");
        // BA goes low every eighth line of the display: 25 times a frame.
        let tr = s.scope("U7", 12, 20e-3, 2000).unwrap();
        assert!((24..=26).contains(&falls(&tr)), "{}", falls(&tr));
        // The CPU's RDY follows it, on the same trigger.
        let rdy = s.scope_triggered(("U7", 12), "U6", 2, 20e-3, 2000).unwrap();
        assert_eq!(tr, rdy);
    }

    #[test]
    fn two_channels_keep_their_phase() {
        let s = on(vec![]);
        let window = 2.0 / PHI_HZ;
        let phi = s.scope_triggered(("U7", 16), "U6", 1, window, 400).unwrap();
        let aec = s.scope("U7", 16, window, 400).unwrap();
        // AEC is low while PHI0 is low.
        let same = phi
            .iter()
            .zip(&aec)
            .filter(|(p, a)| (p.0 < 2.5) == (a.0 < 2.5))
            .count();
        assert!(same > 380, "{same}");
    }

    #[test]
    fn a_dead_gate_or_chip_shows_on_its_neighbours() {
        let dead = |d: &str| {
            on(vec![Fault::Dead {
                component: d.into(),
            }])
        };
        let s = dead("U3");
        for pin in [6, 8, 11] {
            assert_eq!(s.probe_logic("U3", pin).unwrap(), LogicLevel::Floating);
        }
        assert_eq!(s.probe_logic("U4", 22).unwrap(), LogicLevel::Floating);
        assert!(!s.wiring().rom.alive);
        let s = dead("U8");
        for pin in [23, 40, 43, 14, 15, 24, 49] {
            assert_eq!(
                s.probe_logic("U8", pin).unwrap(),
                LogicLevel::Floating,
                "{pin}"
            );
        }
        // The VIC-II still drives its part of the DRAM address.
        assert_eq!(s.probe_logic("U8", 26).unwrap(), LogicLevel::Pulsing);
        let s = dead("U1");
        assert_eq!(s.probe_logic("U1", 2).unwrap(), LogicLevel::Floating);
        assert_eq!(s.probe_logic("U1", 21).unwrap(), LogicLevel::High);
        let s = dead("U20");
        assert_eq!(s.probe_logic("U20", 14).unwrap(), LogicLevel::Low);
        assert_eq!(s.probe_logic("U7", 15).unwrap(), LogicLevel::Low);
    }

    #[test]
    fn a_control_pin_off_its_pad_or_shorted_stops_the_chip() {
        // DRAM without /RAS.
        let s = on(vec![Fault::ColdJoint {
            component: "U10".into(),
            pin: 5,
        }]);
        assert_eq!(s.probe_logic("U10", 5).unwrap(), LogicLevel::Floating);
        assert_eq!(s.probe_logic("U11", 5).unwrap(), LogicLevel::Pulsing);
        assert!(!s.wiring().dram[0].alive && s.wiring().dram[1].alive);
        // R/W of the DRAM held high by one chip: seen on the PLA too.
        let s = on(vec![Fault::StuckPin {
            component: "U11".into(),
            pin: 4,
            level: PinLevel::High,
        }]);
        assert_eq!(s.probe_logic("U8", 23).unwrap(), LogicLevel::High);
        assert!(!s.wiring().dram[0].alive);
    }

    #[test]
    fn a_pressed_key_shows_on_the_matrix() {
        let mut s = on(vec![]);
        s.set_key(7, 4, true); // space
        s.run(5 * crate::machine::CYCLES_PER_FRAME);
        assert_eq!(s.probe_logic("CN1", 20).unwrap(), LogicLevel::Pulsing);
        assert_eq!(s.probe_logic("U1", 14).unwrap(), LogicLevel::Pulsing);
        // RESTORE goes through U23, the PLA and U22 to /NMI.
        assert_eq!(s.probe_logic("U6", 4).unwrap(), LogicLevel::High);
        s.set_restore(true);
        s.run(5 * crate::machine::CYCLES_PER_FRAME);
        assert_eq!(s.probe_logic("U6", 4).unwrap(), LogicLevel::Pulsing);
        assert_eq!(s.probe_logic("U23", 10).unwrap(), LogicLevel::Pulsing);
    }

    #[test]
    fn video_pins_draw_the_picture() {
        let s = on(vec![]);
        // Four lines: four sync pulses down to the tip.
        let line = CYCLES_PER_LINE as f64 / PHI_HZ;
        let tr = s.scope("U7", 15, 4.0 * line, 1000).unwrap();
        let tips = tr
            .windows(2)
            .filter(|w| w[0].0 > 0.8 && w[1].0 < 0.8)
            .count();
        assert!((3..=4).contains(&tips), "{tips}");
        let (lo, hi) = span(&tr);
        assert!(lo < 0.7 && hi > 1.2, "{lo}..{hi}");
        let (lo, hi) = span(&s.scope("U7", 14, 4.0 * line, 1000).unwrap());
        assert!(hi - lo > 0.2, "{lo}..{hi}");
    }

    #[test]
    fn powered_off_is_flat_zero() {
        let s = Simulation::new(builtin::board("250469").unwrap(), vec![]);
        assert!(
            s.scope("U6", 30, 1e-3, 50)
                .unwrap()
                .iter()
                .all(|c| *c == (0.0, 0.0))
        );
    }
}
