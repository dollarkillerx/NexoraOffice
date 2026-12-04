//! What an animation effect really contains: its behaviours.
//!
//! PowerPoint writes an effect (a fade, a fly in, a spin, a motion path) as
//! a handful of small timed behaviours: set an attribute, animate a number,
//! apply a transition filter, scale, rotate, move along a path, change a
//! colour. The reader turns each into a [`Behaviour`]; the show plays them
//! at a time with [`Timing::progress_at`] and [`Expr::eval`] and the rest
//! of this module's small interpreters.
//!
//! Nothing here can fail a file: what cannot be understood reads as `None`
//! or [`BehaviourKind::Other`] and that behaviour does nothing. Every
//! count, length and nesting depth is bounded.
//!
//! Positions and sizes are shares of the slide (PowerPoint's `ppt_x`,
//! `ppt_y`, `ppt_w`, `ppt_h`: the shape's centre and its size, as parts of
//! the slide's width and height).

use std::f64::consts::PI;

/// The longest formula text read.
pub const MAX_EXPR_LEN: usize = 256;
/// The deepest nesting of a formula.
pub const MAX_EXPR_DEPTH: usize = 24;
/// The most commands of a motion path.
pub const MAX_PATH_COMMANDS: usize = 512;
/// The most behaviours kept for one effect.
pub const MAX_BEHAVIOURS: usize = 64;
/// The most keyframes of one animated number.
pub const MAX_KEYS: usize = 64;
/// The most times a behaviour repeats when it says a number.
pub const MAX_REPEATS: f64 = 50.0;

// --- Formulas ---

/// What a formula can name: the shape's own place and size (`#ppt_x` ...)
/// and the progress of the animation (`$`, 0 to 1).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vars {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub progress: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Var {
    X,
    Y,
    W,
    H,
    Progress,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Func {
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Abs,
    Sqrt,
    Exp,
    Ln,
    Floor,
    Ceil,
    Min,
    Max,
    Pow,
    Atan2,
}

impl Func {
    fn from_name(name: &str) -> Option<(Self, usize)> {
        Some(match name {
            "sin" => (Self::Sin, 1),
            "cos" => (Self::Cos, 1),
            "tan" => (Self::Tan, 1),
            "asin" => (Self::Asin, 1),
            "acos" => (Self::Acos, 1),
            "atan" => (Self::Atan, 1),
            "abs" => (Self::Abs, 1),
            "sqrt" => (Self::Sqrt, 1),
            "exp" => (Self::Exp, 1),
            "ln" | "log" => (Self::Ln, 1),
            "floor" => (Self::Floor, 1),
            "ceil" => (Self::Ceil, 1),
            "min" => (Self::Min, 2),
            "max" => (Self::Max, 2),
            "pow" => (Self::Pow, 2),
            "atan2" => (Self::Atan2, 2),
            _ => return None,
        })
    }
}

/// A formula of PowerPoint's animations: numbers, `#ppt_x`-like names (the
/// `#` is optional), `$`, `pi`, `+ - * / ^`, parentheses, unary minus and
/// a few functions.
#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Num(f64),
    Var(Var),
    Neg(Box<Expr>),
    Bin(Op, Box<Expr>, Box<Expr>),
    Call(Func, Vec<Expr>),
}

impl Expr {
    /// Read a formula. `None` for text this program cannot evaluate (a
    /// name it does not know, a wrong bracket, too long, too deep).
    pub fn parse(text: &str) -> Option<Expr> {
        let text = text.trim();
        if text.is_empty() || text.len() > MAX_EXPR_LEN || !text.is_ascii() {
            return None;
        }
        let mut parser = Parser {
            bytes: text.as_bytes(),
            at: 0,
        };
        let expr = parser.sum(0)?;
        parser.skip_space();
        (parser.at == parser.bytes.len()).then_some(expr)
    }

    /// The value with the variables given; `None` when it is not a finite
    /// number (a division by zero, a root of a negative number).
    pub fn eval(&self, vars: &Vars) -> Option<f64> {
        let value = self.value(vars);
        value.filter(|v| v.is_finite())
    }

    fn value(&self, vars: &Vars) -> Option<f64> {
        Some(match self {
            Expr::Num(n) => *n,
            Expr::Var(Var::X) => vars.x,
            Expr::Var(Var::Y) => vars.y,
            Expr::Var(Var::W) => vars.w,
            Expr::Var(Var::H) => vars.h,
            Expr::Var(Var::Progress) => vars.progress,
            Expr::Neg(inner) => -inner.value(vars)?,
            Expr::Bin(op, a, b) => {
                let (a, b) = (a.value(vars)?, b.value(vars)?);
                match op {
                    Op::Add => a + b,
                    Op::Sub => a - b,
                    Op::Mul => a * b,
                    Op::Div => {
                        if b == 0.0 {
                            return None;
                        }
                        a / b
                    }
                    Op::Pow => a.powf(b),
                }
            }
            Expr::Call(func, args) => {
                let first = args.first()?.value(vars)?;
                let second = || args.get(1)?.value(vars);
                match func {
                    Func::Sin => first.sin(),
                    Func::Cos => first.cos(),
                    Func::Tan => first.tan(),
                    Func::Asin => first.asin(),
                    Func::Acos => first.acos(),
                    Func::Atan => first.atan(),
                    Func::Abs => first.abs(),
                    Func::Sqrt => first.sqrt(),
                    Func::Exp => first.exp(),
                    Func::Ln => first.ln(),
                    Func::Floor => first.floor(),
                    Func::Ceil => first.ceil(),
                    Func::Min => first.min(second()?),
                    Func::Max => first.max(second()?),
                    Func::Pow => first.powf(second()?),
                    Func::Atan2 => first.atan2(second()?),
                }
            }
        })
    }

    /// The formula for a plain number.
    pub fn number(n: f64) -> Expr {
        Expr::Num(n)
    }
}

struct Parser<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Parser<'_> {
    fn skip_space(&mut self) {
        while self
            .bytes
            .get(self.at)
            .is_some_and(|b| b.is_ascii_whitespace())
        {
            self.at += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip_space();
        self.bytes.get(self.at).copied()
    }

    fn sum(&mut self, depth: usize) -> Option<Expr> {
        if depth > MAX_EXPR_DEPTH {
            return None;
        }
        let mut left = self.product(depth)?;
        loop {
            let op = match self.peek() {
                Some(b'+') => Op::Add,
                Some(b'-') => Op::Sub,
                _ => return Some(left),
            };
            self.at += 1;
            let right = self.product(depth)?;
            left = Expr::Bin(op, Box::new(left), Box::new(right));
        }
    }

    fn product(&mut self, depth: usize) -> Option<Expr> {
        let mut left = self.unary(depth)?;
        loop {
            let op = match self.peek() {
                Some(b'*') => Op::Mul,
                Some(b'/') => Op::Div,
                _ => return Some(left),
            };
            self.at += 1;
            let right = self.unary(depth)?;
            left = Expr::Bin(op, Box::new(left), Box::new(right));
        }
    }

    fn unary(&mut self, depth: usize) -> Option<Expr> {
        if depth > MAX_EXPR_DEPTH {
            return None;
        }
        match self.peek()? {
            b'-' => {
                self.at += 1;
                Some(Expr::Neg(Box::new(self.unary(depth + 1)?)))
            }
            b'+' => {
                self.at += 1;
                self.unary(depth + 1)
            }
            _ => self.power(depth),
        }
    }

    fn power(&mut self, depth: usize) -> Option<Expr> {
        let base = self.atom(depth)?;
        if self.peek() == Some(b'^') {
            self.at += 1;
            let exponent = self.unary(depth + 1)?;
            return Some(Expr::Bin(Op::Pow, Box::new(base), Box::new(exponent)));
        }
        Some(base)
    }

    fn atom(&mut self, depth: usize) -> Option<Expr> {
        match self.peek()? {
            b'(' => {
                self.at += 1;
                let inner = self.sum(depth + 1)?;
                (self.peek()? == b')').then_some(())?;
                self.at += 1;
                Some(inner)
            }
            b'$' => {
                self.at += 1;
                Some(Expr::Var(Var::Progress))
            }
            b'#' => {
                self.at += 1;
                self.name(depth)
            }
            b'0'..=b'9' | b'.' => self.number(),
            b if b.is_ascii_alphabetic() || b == b'_' => self.name(depth),
            _ => None,
        }
    }

    fn number(&mut self) -> Option<Expr> {
        let start = self.at;
        while self
            .bytes
            .get(self.at)
            .is_some_and(|b| b.is_ascii_digit() || *b == b'.')
        {
            self.at += 1;
        }
        // An exponent: `1E-6`, but not a name after a number.
        if matches!(self.bytes.get(self.at), Some(b'e' | b'E')) {
            let mut look = self.at + 1;
            if matches!(self.bytes.get(look), Some(b'+' | b'-')) {
                look += 1;
            }
            if self.bytes.get(look).is_some_and(u8::is_ascii_digit) {
                while self.bytes.get(look).is_some_and(u8::is_ascii_digit) {
                    look += 1;
                }
                self.at = look;
            }
        }
        let text = std::str::from_utf8(&self.bytes[start..self.at]).ok()?;
        let value: f64 = text.parse().ok()?;
        value.is_finite().then_some(Expr::Num(value))
    }

    fn name(&mut self, depth: usize) -> Option<Expr> {
        let start = self.at;
        while self
            .bytes
            .get(self.at)
            .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'.')
        {
            self.at += 1;
        }
        let name = std::str::from_utf8(&self.bytes[start..self.at]).ok()?;
        match name {
            "ppt_x" => return Some(Expr::Var(Var::X)),
            "ppt_y" => return Some(Expr::Var(Var::Y)),
            "ppt_w" => return Some(Expr::Var(Var::W)),
            "ppt_h" => return Some(Expr::Var(Var::H)),
            "pi" => return Some(Expr::Num(PI)),
            _ => {}
        }
        let (func, arity) = Func::from_name(name)?;
        (self.peek()? == b'(').then_some(())?;
        self.at += 1;
        let mut args = Vec::new();
        loop {
            args.push(self.sum(depth + 1)?);
            match self.peek()? {
                b',' => self.at += 1,
                b')' => {
                    self.at += 1;
                    break;
                }
                _ => return None,
            }
            if args.len() > arity {
                return None;
            }
        }
        (args.len() == arity).then_some(Expr::Call(func, args))
    }
}

// --- Time ---

/// How often a behaviour repeats.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Repeat {
    /// A number of times (1 is "once"; may be fractional).
    Times(f64),
    /// Until the slide ends.
    Indefinite,
}

impl Repeat {
    /// `repeatCount` is in thousandths of a time, or the word
    /// `indefinite`.
    pub fn from_attr(text: Option<&str>) -> Self {
        match text.map(str::trim) {
            Some("indefinite") => Self::Indefinite,
            Some(n) => match n.parse::<f64>() {
                Ok(n) if n.is_finite() && n > 0.0 => Self::Times((n / 1000.0).min(MAX_REPEATS)),
                _ => Self::Times(1.0),
            },
            None => Self::Times(1.0),
        }
    }
}

/// When a behaviour acts, within its effect.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timing {
    /// After the effect starts.
    pub delay_ms: u32,
    pub duration_ms: u32,
    /// The shares of the time spent speeding up and slowing down.
    pub accel: f32,
    pub decel: f32,
    /// After the run it goes back (the same time again).
    pub auto_rev: bool,
    pub repeat: Repeat,
    /// What it did stays when it is over (`fill="hold"`); else it goes.
    pub hold: bool,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            delay_ms: 0,
            duration_ms: 1,
            accel: 0.0,
            decel: 0.0,
            auto_rev: false,
            repeat: Repeat::Times(1.0),
            hold: true,
        }
    }
}

impl Timing {
    /// Whether it repeats until the slide ends.
    pub fn is_endless(&self) -> bool {
        self.repeat == Repeat::Indefinite
    }

    /// One run, there and back when it reverses.
    fn cycle_ms(&self) -> f64 {
        let one = f64::from(self.duration_ms.max(1));
        if self.auto_rev { one * 2.0 } else { one }
    }

    /// When it ends, after the effect starts, for an endless one after
    /// one run.
    pub fn end_ms(&self) -> u64 {
        let times = match self.repeat {
            Repeat::Times(n) => n.max(0.0),
            Repeat::Indefinite => 1.0,
        };
        let total = (self.cycle_ms() * times).min(f64::from(crate::show::MAX_DURATION_MS));
        u64::from(self.delay_ms) + total as u64
    }

    /// How far along (0 to 1, after speeding up and slowing down) it is
    /// `t_ms` after its effect started. `None` before it starts, and after
    /// it ended when it does not hold. An infinite `t_ms` is "for ever
    /// after".
    pub fn progress_at(&self, t_ms: f64) -> Option<f32> {
        let local = t_ms - f64::from(self.delay_ms);
        if local.is_nan() || local < 0.0 {
            return None;
        }
        let one = f64::from(self.duration_ms.max(1));
        let cycle = self.cycle_ms();
        let times = match self.repeat {
            Repeat::Times(n) => n.max(0.0),
            Repeat::Indefinite => f64::INFINITY,
        };
        let total = cycle * times;
        let position;
        if local.is_infinite() && total.is_infinite() {
            position = 0.0;
        } else if local >= total {
            if !self.hold {
                return None;
            }
            // It ends where its last run ends.
            let rest = total % cycle;
            position = if rest == 0.0 {
                if self.auto_rev { 0.0 } else { one }
            } else {
                rest
            };
        } else {
            position = local % cycle;
        }
        let raw = if position <= one {
            position / one
        } else {
            2.0 - position / one
        };
        Some(shape(raw.clamp(0.0, 1.0) as f32, self.accel, self.decel))
    }

    /// Whether it is in the middle of its run at `t_ms`.
    pub fn is_running(&self, t_ms: f64) -> bool {
        let local = t_ms - f64::from(self.delay_ms);
        if local.is_nan() || local < 0.0 {
            return false;
        }
        match self.repeat {
            Repeat::Indefinite => true,
            Repeat::Times(n) => local < self.cycle_ms() * n.max(0.0),
        }
    }
}

/// Speed up for the first `accel` and slow down for the last `decel` of
/// the time, the rest at a steady speed, arriving together.
pub fn shape(p: f32, accel: f32, decel: f32) -> f32 {
    let a = accel.clamp(0.0, 1.0);
    let d = decel.clamp(0.0, 1.0 - a);
    if a + d <= 0.0 {
        return p;
    }
    let r = 1.0 / (1.0 - a / 2.0 - d / 2.0);
    if a > 0.0 && p < a {
        r * p * p / (2.0 * a)
    } else if d > 0.0 && p > 1.0 - d {
        1.0 - r * (1.0 - p) * (1.0 - p) / (2.0 * d)
    } else {
        r * (p - a / 2.0)
    }
}

// --- What a behaviour changes ---

/// The attributes the player knows how to change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Attr {
    /// `ppt_x`, `ppt_y`: the centre, as a share of the slide.
    X,
    Y,
    /// `ppt_w`, `ppt_h`: the size, as a share of the slide.
    W,
    H,
    /// `style.rotation`: degrees.
    Rotation,
    /// `style.opacity`: 0 to 1.
    Opacity,
    /// `style.visibility`.
    Visibility,
    /// `fillcolor`, `stroke.color`, `style.color` (the text).
    FillColour,
    LineColour,
    TextColour,
    /// Anything else (`xshear`, `fill.on` ...): the behaviour does nothing.
    Other(String),
}

impl Attr {
    pub fn from_name(name: &str) -> Self {
        match name.trim() {
            "ppt_x" => Self::X,
            "ppt_y" => Self::Y,
            "ppt_w" => Self::W,
            "ppt_h" => Self::H,
            "style.rotation" | "r" => Self::Rotation,
            "style.opacity" => Self::Opacity,
            "style.visibility" => Self::Visibility,
            "fillcolor" | "fill.color" => Self::FillColour,
            "stroke.color" => Self::LineColour,
            "style.color" => Self::TextColour,
            other => Self::Other(other.to_owned()),
        }
    }
}

/// What a `set` sets.
#[derive(Clone, Debug, PartialEq)]
pub enum SetValue {
    Visible(bool),
    Number(Expr),
    Colour(Colour),
    /// A word the player does not use.
    Other,
}

/// How an animated number moves between keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Calc {
    #[default]
    Linear,
    /// Jumps from key to key.
    Discrete,
    /// The formula of the key it is in gives the value, with `$` the
    /// progress of the whole animation.
    Formula,
}

/// A keyframe of an animated number: when (0 to 1 of the run), and the
/// value, which may be a formula.
#[derive(Clone, Debug, PartialEq)]
pub struct Key {
    pub at: f32,
    /// `None`: a value this program cannot read.
    pub value: Option<Expr>,
    /// A formula that gives the value instead (`fmla`), `$` being the
    /// progress of the whole run.
    pub formula: Option<Expr>,
}

/// A colour of an animation: an RGB value, or a theme colour by name until
/// the reader has the theme to give it its RGB.
#[derive(Clone, Debug, PartialEq)]
pub enum Colour {
    Rgb([u8; 3]),
    Scheme(String),
}

/// A transition filter of an `animEffect`, as an effect uses it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Orient {
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Corner {
    LeftDown,
    LeftUp,
    RightDown,
    RightUp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    Fade,
    /// The side the edge starts from.
    Wipe(Side),
    Blinds(Orient),
    Box(bool),
    Checkerboard(Orient),
    Circle(bool),
    Diamond(bool),
    Dissolve,
    Plus(bool),
    RandomBar(Orient),
    /// The side the picture comes in from.
    Slide(Side),
    Strips(Corner),
    Wedge,
    Wheel(u8),
    /// Doors opening (`out`) or closing (`in`).
    Barn(Orient, bool),
    /// Not known: drawn as a fade.
    Other,
}

impl Filter {
    /// `fade`, `wipe(down)`, `blinds(horizontal)` ...
    pub fn parse(text: &str) -> Self {
        let text = text.trim();
        let (name, arg) = match text.split_once('(') {
            Some((name, rest)) => (name.trim(), rest.trim_end_matches(')').trim()),
            None => (text, ""),
        };
        let orient = |default: Orient| match arg {
            "vertical" => Orient::Vertical,
            "horizontal" => Orient::Horizontal,
            _ => default,
        };
        match name {
            "fade" | "image" => Self::Fade,
            "wipe" => Self::Wipe(match arg {
                "up" => Side::Top,
                "down" => Side::Bottom,
                "right" => Side::Right,
                _ => Side::Left,
            }),
            "blinds" => Self::Blinds(orient(Orient::Horizontal)),
            "box" => Self::Box(arg != "out"),
            "checkerboard" => Self::Checkerboard(if arg == "down" {
                Orient::Vertical
            } else {
                Orient::Horizontal
            }),
            "circle" => Self::Circle(arg != "out"),
            "diamond" => Self::Diamond(arg != "out"),
            "dissolve" => Self::Dissolve,
            "plus" => Self::Plus(arg != "out"),
            "randombar" => Self::RandomBar(orient(Orient::Horizontal)),
            "slide" => Self::Slide(match arg {
                "fromTop" => Side::Top,
                "fromRight" => Side::Right,
                "fromBottom" => Side::Bottom,
                _ => Side::Left,
            }),
            "strips" => Self::Strips(match arg {
                "downLeft" => Corner::LeftDown,
                "upLeft" => Corner::LeftUp,
                "upRight" => Corner::RightUp,
                _ => Corner::RightDown,
            }),
            "wedge" => Self::Wedge,
            "wheel" => Self::Wheel(arg.parse::<u8>().unwrap_or(1).clamp(1, 16)),
            "barn" => Self::Barn(
                if arg.ends_with("Vertical") {
                    Orient::Vertical
                } else {
                    Orient::Horizontal
                },
                !arg.starts_with("out"),
            ),
            _ => Self::Other,
        }
    }
}

/// One command of a motion path, in shares of the slide, absolute.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PathCmd {
    Move((f64, f64)),
    Line((f64, f64)),
    Cubic((f64, f64), (f64, f64), (f64, f64)),
    Close,
}

/// Read a motion path (`M x y L x y C x y x y x y Z E`, lower case for
/// relative points; numbers may be in scientific notation). Commands that
/// do not parse stop the path there; nothing is ever an error.
pub fn parse_path(text: &str) -> Vec<PathCmd> {
    let mut out = Vec::new();
    let mut words = text.split_whitespace().peekable();
    let mut current = (0.0, 0.0);
    let mut start = (0.0, 0.0);
    let mut command = 'M';
    let mut numbers: Vec<f64> = Vec::new();
    let flush = |command: char,
                 numbers: &mut Vec<f64>,
                 out: &mut Vec<PathCmd>,
                 current: &mut (f64, f64),
                 start: &mut (f64, f64)| {
        let relative = command.is_ascii_lowercase();
        let base = if relative { *current } else { (0.0, 0.0) };
        let point = |i: usize| (base.0 + numbers[i], base.1 + numbers[i + 1]);
        match command.to_ascii_uppercase() {
            'M' if numbers.len() >= 2 => {
                *current = point(0);
                *start = *current;
                out.push(PathCmd::Move(*current));
            }
            'L' if numbers.len() >= 2 => {
                *current = point(0);
                out.push(PathCmd::Line(*current));
            }
            'C' if numbers.len() >= 6 => {
                let (a, b, c) = (point(0), point(2), point(4));
                *current = c;
                out.push(PathCmd::Cubic(a, b, c));
            }
            _ => {}
        }
        numbers.clear();
    };
    let arity = |command: char| match command.to_ascii_uppercase() {
        'M' | 'L' => 2,
        'C' => 6,
        _ => usize::MAX,
    };
    while let Some(word) = words.next() {
        if out.len() >= MAX_PATH_COMMANDS {
            break;
        }
        let mut chars = word.chars();
        let first = chars.next().unwrap_or(' ');
        if first.is_ascii_alphabetic() && !word.contains(|c: char| c.is_ascii_digit()) {
            flush(command, &mut numbers, &mut out, &mut current, &mut start);
            match first.to_ascii_uppercase() {
                'M' | 'L' | 'C' => command = first,
                'Z' => {
                    out.push(PathCmd::Close);
                    current = start;
                }
                'E' => break,
                _ => break,
            }
            continue;
        }
        let Ok(n) = word.parse::<f64>() else { break };
        if !n.is_finite() {
            break;
        }
        numbers.push(n);
        if numbers.len() == arity(command) {
            flush(command, &mut numbers, &mut out, &mut current, &mut start);
            // More numbers after an M mean lines.
            if command == 'M' {
                command = 'L';
            } else if command == 'm' {
                command = 'l';
            }
        }
    }
    out
}

/// The path as straight pieces (curves cut in 16), for walking along it.
pub fn flatten_path(path: &[PathCmd]) -> Vec<(f64, f64)> {
    let mut points: Vec<(f64, f64)> = Vec::new();
    let mut start = (0.0, 0.0);
    for cmd in path {
        match *cmd {
            PathCmd::Move(p) => {
                start = p;
                points.push(p);
            }
            PathCmd::Line(p) => points.push(p),
            PathCmd::Cubic(a, b, c) => {
                let from = points.last().copied().unwrap_or((0.0, 0.0));
                for i in 1..=16 {
                    let t = f64::from(i) / 16.0;
                    let u = 1.0 - t;
                    points.push((
                        u * u * u * from.0
                            + 3.0 * u * u * t * a.0
                            + 3.0 * u * t * t * b.0
                            + t * t * t * c.0,
                        u * u * u * from.1
                            + 3.0 * u * u * t * a.1
                            + 3.0 * u * t * t * b.1
                            + t * t * t * c.1,
                    ));
                }
            }
            PathCmd::Close => points.push(start),
        }
    }
    points
}

/// The point `share` (0 to 1) of the way along a flattened path, by
/// length.
pub fn point_along(points: &[(f64, f64)], share: f64) -> (f64, f64) {
    let Some(&first) = points.first() else {
        return (0.0, 0.0);
    };
    let length = |a: (f64, f64), b: (f64, f64)| ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
    let total: f64 = points.windows(2).map(|w| length(w[0], w[1])).sum();
    if total <= 0.0 {
        return first;
    }
    let mut left = share.clamp(0.0, 1.0) * total;
    for w in points.windows(2) {
        let piece = length(w[0], w[1]);
        if left <= piece && piece > 0.0 {
            let t = left / piece;
            return (
                w[0].0 + (w[1].0 - w[0].0) * t,
                w[0].1 + (w[1].1 - w[0].1) * t,
            );
        }
        left -= piece;
    }
    points.last().copied().unwrap_or(first)
}

/// What one behaviour does.
#[derive(Clone, Debug, PartialEq)]
pub enum BehaviourKind {
    /// `p:set`: at its start the attribute takes the value, and keeps it
    /// while the behaviour holds.
    Set { attr: Attr, value: SetValue },
    /// `p:anim`: a number moves from `from` to `to`, or by `by`, or
    /// through keys.
    Anim {
        attr: Attr,
        calc: Calc,
        keys: Vec<Key>,
        from: Option<Expr>,
        to: Option<Expr>,
        by: Option<Expr>,
        /// `additive="sum"`: added to what the attribute is.
        sum: bool,
    },
    /// `p:animEffect`: a transition filter, coming in or going out.
    Filter { filter: Filter, enter: bool },
    /// `p:animScale`, as ratios (1 is the size it has).
    Scale {
        from: Option<(f64, f64)>,
        to: Option<(f64, f64)>,
        by: Option<(f64, f64)>,
    },
    /// `p:animRot`, in degrees.
    Rotate {
        from: Option<f64>,
        to: Option<f64>,
        by: Option<f64>,
    },
    /// `p:animMotion`: along a path, in shares of the slide, from where
    /// the shape is.
    Motion { path: Vec<PathCmd> },
    /// `p:animClr`: a colour moves to another (`by` adds to each of the
    /// red, green and blue, as a share of 255).
    Colour {
        attr: Attr,
        from: Option<Colour>,
        to: Option<Colour>,
        by: Option<[f64; 3]>,
    },
    /// Sound, video, commands and everything else: does nothing.
    Other,
}

/// A timed part of an effect.
#[derive(Clone, Debug, PartialEq)]
pub struct Behaviour {
    pub timing: Timing,
    pub kind: BehaviourKind,
}

impl Behaviour {
    /// Whether the player can do something with it.
    pub fn is_playable(&self) -> bool {
        match &self.kind {
            BehaviourKind::Set { attr, value } => {
                !matches!(attr, Attr::Other(_)) && !matches!(value, SetValue::Other)
            }
            BehaviourKind::Anim { attr, .. } => !matches!(attr, Attr::Other(_)),
            BehaviourKind::Other => false,
            BehaviourKind::Colour { attr, .. } => !matches!(attr, Attr::Other(_)),
            _ => true,
        }
    }
}

/// The colour a ratio of the way between two, in RGB.
pub fn mix(from: [u8; 3], to: [u8; 3], t: f64) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    let channel = |a: u8, b: u8| (f64::from(a) + (f64::from(b) - f64::from(a)) * t).round() as u8;
    [
        channel(from[0], to[0]),
        channel(from[1], to[1]),
        channel(from[2], to[2]),
    ]
}

#[cfg(test)]
#[path = "behave_tests.rs"]
mod tests;
