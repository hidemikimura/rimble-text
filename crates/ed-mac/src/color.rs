//! 色と、Sublime Text の配色ファイルの色の書き方の読み取り。AppKit 非依存。
//!
//! 受け付ける書き方（https://www.sublimetext.com/docs/color_schemes.html と minihtml の Colors）:
//! `#RGB`・`#RGBA`・`#RRGGBB`・`#RRGGBBAA`、`rgb()`・`rgba()`、`hsl()`・`hsla()`、`hwb()`、CSS の色名と
//! `transparent`、`var(名前)`、`color(色 調整…)`。調整は `alpha()`/`a()`、`lightness()`/`l()`、
//! `saturation()`/`s()`（値そのもの、または `+ 10%`・`- 10%` の増減）、`blend()`/`blenda()`、`min-contrast()`。
//!
//! `blend(色 割合)` の割合は、Sublime の配色（明るい配色の溝を `color(white blend(black 95%))` と書くもの）に
//! 合わせて「元の色を残す割合」と読む。結果の不透明度は元の色のもの（`blenda` は不透明度も混ぜる）。

use crate::color_names::named_color;

/// 色（各成分 0〜1、sRGB）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Rgba {
    pub const BLACK: Rgba = Rgba::rgb(0.0, 0.0, 0.0);
    pub const WHITE: Rgba = Rgba::rgb(1.0, 1.0, 1.0);

    pub const fn rgb(r: f32, g: f32, b: f32) -> Rgba {
        Rgba { r, g, b, a: 1.0 }
    }

    pub fn to_array(self) -> [f32; 4] {
        [self.r, self.g, self.b, self.a]
    }

    pub fn with_alpha(self, a: f32) -> Rgba {
        Rgba { a: a.clamp(0.0, 1.0), ..self }
    }

    /// `self` を `keep` の割合で残し、`other` を混ぜる（不透明度は `self` のまま）。
    pub fn mix(self, other: Rgba, keep: f32) -> Rgba {
        let k = keep.clamp(0.0, 1.0);
        let lerp = |x: f32, y: f32| x * k + y * (1.0 - k);
        Rgba { r: lerp(self.r, other.r), g: lerp(self.g, other.g), b: lerp(self.b, other.b), a: self.a }
    }

    /// 相対輝度（WCAG）。
    pub fn luminance(self) -> f32 {
        let linear = |c: f32| if c <= 0.039_28 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
        0.2126 * linear(self.r) + 0.7152 * linear(self.g) + 0.0722 * linear(self.b)
    }

    /// コントラスト比（WCAG、1〜21）。
    pub fn contrast(self, other: Rgba) -> f32 {
        let (x, y) = (self.luminance(), other.luminance());
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    fn to_hsl(self) -> (f32, f32, f32) {
        let max = self.r.max(self.g).max(self.b);
        let min = self.r.min(self.g).min(self.b);
        let l = (max + min) / 2.0;
        let d = max - min;
        if d <= f32::EPSILON {
            return (0.0, 0.0, l);
        }
        let s = d / (1.0 - (2.0 * l - 1.0).abs());
        let h = if max == self.r {
            ((self.g - self.b) / d).rem_euclid(6.0)
        } else if max == self.g {
            (self.b - self.r) / d + 2.0
        } else {
            (self.r - self.g) / d + 4.0
        };
        (h * 60.0, s, l)
    }

    fn from_hsl(h: f32, s: f32, l: f32, a: f32) -> Rgba {
        let s = s.clamp(0.0, 1.0);
        let l = l.clamp(0.0, 1.0);
        let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
        let h = h.rem_euclid(360.0) / 60.0;
        let x = c * (1.0 - (h.rem_euclid(2.0) - 1.0).abs());
        let (r, g, b) = match h as u32 {
            0 => (c, x, 0.0),
            1 => (x, c, 0.0),
            2 => (0.0, c, x),
            3 => (0.0, x, c),
            4 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        let m = l - c / 2.0;
        Rgba { r: r + m, g: g + m, b: b + m, a: a.clamp(0.0, 1.0) }
    }
}

/// 色の書き方を読む。`var(名前)` は `vars` で引く（見つからなければ誤り）。誤りは日本語の説明。
pub fn parse_color(text: &str, vars: &mut dyn FnMut(&str) -> Result<Rgba, String>) -> Result<Rgba, String> {
    let mut parser = Parser { text, pos: 0, vars };
    let color = parser.color()?;
    parser.skip_space();
    if parser.pos < text.len() {
        return Err(format!("「{}」の後ろが読めません", &text[..parser.pos]));
    }
    Ok(color)
}

struct Parser<'a, 'v> {
    text: &'a str,
    pos: usize,
    vars: &'v mut dyn FnMut(&str) -> Result<Rgba, String>,
}

impl Parser<'_, '_> {
    fn rest(&self) -> &str {
        &self.text[self.pos..]
    }

    fn skip_space(&mut self) {
        let trimmed = self.rest().trim_start();
        self.pos = self.text.len() - trimmed.len();
    }

    fn eat(&mut self, c: char) -> bool {
        self.skip_space();
        if self.rest().starts_with(c) {
            self.pos += c.len_utf8();
            true
        } else {
            false
        }
    }

    fn expect(&mut self, c: char) -> Result<(), String> {
        if self.eat(c) { Ok(()) } else { Err(format!("「{c}」が必要です（{} 文字目）", self.pos + 1)) }
    }

    /// 英字・数字・`-`・`_` の並び（関数名・色名・変数名）。
    fn word(&mut self) -> &str {
        self.skip_space();
        let start = self.pos;
        let len = self
            .rest()
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
            .unwrap_or(self.rest().len());
        self.pos += len;
        &self.text[start..self.pos]
    }

    fn color(&mut self) -> Result<Rgba, String> {
        self.skip_space();
        if self.eat('#') {
            let digits = self.word().to_owned();
            return hex(&digits);
        }
        let name = self.word().to_ascii_lowercase();
        if name.is_empty() {
            return Err(format!("色が必要です（{} 文字目）", self.pos + 1));
        }
        if !self.eat('(') {
            return named_color(&name).ok_or_else(|| format!("「{name}」という色はありません"));
        }
        let color = match name.as_str() {
            "rgb" | "rgba" => self.rgb()?,
            "hsl" | "hsla" => self.hsl()?,
            "hwb" => self.hwb()?,
            "var" => {
                let var = self.word().to_owned();
                (self.vars)(&var)?
            }
            "color" => self.color_mod()?,
            _ => return Err(format!("「{name}()」は使えません")),
        };
        self.expect(')')?;
        Ok(color)
    }

    /// 数（`%` 付きなら 0〜1 に直す）。`percent` は `%` が付いていたか。
    fn number(&mut self) -> Result<(f32, bool), String> {
        self.skip_space();
        let len = self
            .rest()
            .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == '+'))
            .unwrap_or(self.rest().len());
        let token = &self.rest()[..len];
        let value: f32 = token
            .parse()
            .ok()
            .filter(|v: &f32| v.is_finite())
            .ok_or_else(|| format!("数が必要です（{} 文字目）", self.pos + 1))?;
        self.pos += len;
        let percent = self.rest().starts_with('%');
        if percent {
            self.pos += 1;
        }
        Ok(if percent { (value / 100.0, true) } else { (value, false) })
    }

    /// 区切りのカンマ（空白だけでもよい）。
    fn separator(&mut self) {
        self.eat(',');
    }

    fn alpha_arg(&mut self) -> Result<f32, String> {
        self.skip_space();
        if self.rest().starts_with(')') {
            return Ok(1.0);
        }
        self.separator();
        Ok(self.number()?.0)
    }

    fn rgb(&mut self) -> Result<Rgba, String> {
        let channel = |p: &mut Self| -> Result<f32, String> {
            let (value, percent) = p.number()?;
            p.separator();
            Ok(if percent { value } else { value / 255.0 })
        };
        let (r, g, b) = (channel(self)?, channel(self)?, channel(self)?);
        let a = self.alpha_arg()?;
        Ok(Rgba { r: r.clamp(0.0, 1.0), g: g.clamp(0.0, 1.0), b: b.clamp(0.0, 1.0), a: a.clamp(0.0, 1.0) })
    }

    fn hsl(&mut self) -> Result<Rgba, String> {
        let h = self.number()?.0;
        self.separator();
        let s = self.number()?.0;
        self.separator();
        let l = self.number()?.0;
        let a = self.alpha_arg()?;
        Ok(Rgba::from_hsl(h, s, l, a))
    }

    fn hwb(&mut self) -> Result<Rgba, String> {
        let h = self.number()?.0;
        self.separator();
        let w = self.number()?.0;
        self.separator();
        let black = self.number()?.0;
        let a = self.alpha_arg()?;
        let (w, black) = (w.clamp(0.0, 1.0), black.clamp(0.0, 1.0));
        let (w, black) = if w + black > 1.0 { (w / (w + black), black / (w + black)) } else { (w, black) };
        let pure = Rgba::from_hsl(h, 1.0, 0.5, a);
        let scale = |c: f32| c * (1.0 - w - black) + w;
        Ok(Rgba { r: scale(pure.r), g: scale(pure.g), b: scale(pure.b), a: pure.a })
    }

    /// `color(元の色 調整…)`。
    fn color_mod(&mut self) -> Result<Rgba, String> {
        let mut color = self.color()?;
        loop {
            self.skip_space();
            if self.rest().starts_with(')') || self.rest().is_empty() {
                return Ok(color);
            }
            let adjuster = self.word().to_ascii_lowercase();
            self.expect('(')?;
            color = self.adjust(color, &adjuster)?;
            self.expect(')')?;
        }
    }

    fn adjust(&mut self, color: Rgba, adjuster: &str) -> Result<Rgba, String> {
        match adjuster {
            "alpha" | "a" => {
                let (value, relative) = self.amount()?;
                Ok(color.with_alpha(if relative { color.a + value } else { value }))
            }
            "lightness" | "l" | "saturation" | "s" => {
                let (value, relative) = self.amount()?;
                let (h, s, l) = color.to_hsl();
                let lightness = adjuster.starts_with('l');
                let current = if lightness { l } else { s };
                let next = if relative { current + value } else { value };
                Ok(if lightness { Rgba::from_hsl(h, s, next, color.a) } else { Rgba::from_hsl(h, next, l, color.a) })
            }
            "blend" | "blenda" => {
                let other = self.color()?;
                let keep = self.number()?.0;
                let space = self.word().to_ascii_lowercase();
                let mut mixed = if space == "hsl" { blend_hsl(color, other, keep) } else { color.mix(other, keep) };
                if adjuster == "blenda" {
                    mixed.a = (color.a * keep + other.a * (1.0 - keep)).clamp(0.0, 1.0);
                }
                Ok(mixed)
            }
            "min-contrast" => {
                let background = self.color()?;
                let ratio = self.number()?.0;
                Ok(min_contrast(color, background, ratio))
            }
            _ => Err(format!("「{adjuster}()」という調整はありません")),
        }
    }

    /// 調整の値。`+ 10%`・`- 0.1` のように符号が先にあれば増減（2つ目が `true`）。
    fn amount(&mut self) -> Result<(f32, bool), String> {
        self.skip_space();
        let sign = match self.rest().chars().next() {
            Some('+') if self.rest()[1..].starts_with(char::is_whitespace) => 1.0,
            Some('-') if self.rest()[1..].starts_with(char::is_whitespace) => -1.0,
            _ => return Ok((self.number()?.0, false)),
        };
        self.pos += 1;
        Ok((sign * self.number()?.0, true))
    }
}

fn hex(digits: &str) -> Result<Rgba, String> {
    let wrong = || format!("「#{digits}」は色として読めません");
    let nibble = |c: u8| (c as char).to_digit(16).map(|v| v as f32).ok_or_else(wrong);
    let bytes = digits.as_bytes();
    let channels: Vec<f32> = match bytes.len() {
        3 | 4 => bytes.iter().map(|&c| nibble(c).map(|v| v * 17.0 / 255.0)).collect::<Result<_, _>>()?,
        6 | 8 => bytes
            .chunks(2)
            .map(|pair| Ok((nibble(pair[0])? * 16.0 + nibble(pair[1])?) / 255.0))
            .collect::<Result<_, String>>()?,
        _ => return Err(wrong()),
    };
    Ok(Rgba { r: channels[0], g: channels[1], b: channels[2], a: channels.get(3).copied().unwrap_or(1.0) })
}

fn blend_hsl(base: Rgba, other: Rgba, keep: f32) -> Rgba {
    let (h1, s1, l1) = base.to_hsl();
    let (h2, s2, l2) = other.to_hsl();
    let lerp = |x: f32, y: f32| x * keep + y * (1.0 - keep);
    // 色相は近い向きに回す（350° と 10° の間は 0° を通る）。
    let h2 = if h2 - h1 > 180.0 {
        h2 - 360.0
    } else if h1 - h2 > 180.0 {
        h2 + 360.0
    } else {
        h2
    };
    Rgba::from_hsl(lerp(h1, h2), lerp(s1, s2), lerp(l1, l2), base.a)
}

/// `background` に対するコントラスト比が `ratio` 以上になるまで、明るさを背景から遠ざける。
fn min_contrast(color: Rgba, background: Rgba, ratio: f32) -> Rgba {
    const STEPS: u32 = 100;
    let (h, s, l) = color.to_hsl();
    // 白と黒のうち背景との差が大きい方へ動かす（中間の明るさの背景でも届く向きを選ぶ）。
    let toward = if Rgba::WHITE.contrast(background) >= Rgba::BLACK.contrast(background) { 1.0 } else { -1.0 };
    (0..=STEPS)
        .map(|i| Rgba::from_hsl(h, s, l + toward * i as f32 / STEPS as f32, color.a))
        .find(|candidate| candidate.contrast(background) >= ratio)
        .unwrap_or(Rgba::from_hsl(h, s, if toward > 0.0 { 1.0 } else { 0.0 }, color.a))
}

#[cfg(test)]
#[path = "color_tests.rs"]
mod tests;
