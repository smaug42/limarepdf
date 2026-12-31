//! A line of text being typed with a style for each character (the line styles design,
//! section 6): typed text takes the style of the text around it; Bold, Italic, Underline,
//! Strikethrough, the font, size and colour change what is selected, the word at the caret,
//! or what is typed next, as in a word processor; and the line goes to core in parts, with
//! its underlines and strike-throughs over them.

use crate::editor::{same_color, word_around, TextAlign};
use crate::{font_list, page_text};
use limarepdf_core::{
    DecoKind, Decorated, Decoration, Family, FontChoice, PageObject, ParagraphFormat, PartFont,
    TextPart, TextSpan,
};

/// A character's underline or strike-through (NEW-07).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Deco {
    #[default]
    None,
    /// At its font's own place and thickness, in its colour: one LimarePDF draws.
    Font,
    /// As the page drew it: in the look of the decoration of the text as read that it was
    /// read as (its index in [`Styled`]'s list).
    Read(usize),
}

impl Deco {
    pub fn on(self) -> bool {
        self != Deco::None
    }
}

/// A style a command switches on or off by Word's rule: all of what it changes having it
/// turns it off, otherwise all of it takes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    Bold,
    Italic,
    Underline,
    Strikethrough,
}

/// How a character's underline or strike-through is drawn while it is typed.
#[derive(Clone, Debug, PartialEq)]
pub enum DrawnDeco {
    /// At its font's own place, in its colour.
    Font,
    /// In a look read from the page: its bands (each one's centre above the baseline and
    /// thickness, in ems) and its colour.
    Look(Vec<(f32, f32)>, [f32; 3]),
}

/// How a character is set.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CharStyle {
    /// The font as the inspector shows it.
    pub font: FontChoice,
    /// The line's part ([`PageObject::spans`]) the character came from, or was typed in:
    /// it is written in that part's own font while `font` is still the one the part was
    /// found in.
    pub span: Option<usize>,
    pub size: f32,
    pub color: [f32; 3],
    /// How far it is raised above the line's baseline, in points (lowered when below
    /// zero).
    pub rise: f32,
    pub underline: Deco,
    pub strike: Deco,
}

impl Default for CharStyle {
    fn default() -> Self {
        Self {
            font: FontChoice::default(),
            span: None,
            size: 12.0,
            color: [0.0; 3],
            rise: 0.0,
            underline: Deco::None,
            strike: Deco::None,
        }
    }
}

impl CharStyle {
    /// Its underline, or its strike-through.
    pub fn deco(&self, kind: DecoKind) -> Deco {
        match kind {
            DecoKind::Underline => self.underline,
            DecoKind::Strike => self.strike,
        }
    }

    fn deco_mut(&mut self, kind: DecoKind) -> &mut Deco {
        match kind {
            DecoKind::Underline => &mut self.underline,
            DecoKind::Strike => &mut self.strike,
        }
    }
}

/// What the inspector shows for a selection: each value, or `None` where the selection
/// mixes them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    pub font: Option<FontChoice>,
    pub size: Option<f32>,
    pub color: Option<[f32; 3]>,
    /// All of it is bold.
    pub bold: bool,
    /// All of it is italic.
    pub italic: bool,
    /// All of it is underlined.
    pub underline: bool,
    /// All of it is struck through.
    pub strike: bool,
}

/// Text with a style for each character.
#[derive(Clone, Debug, Default)]
pub struct Styled {
    text: String,
    /// One per character of `text`.
    styles: Vec<CharStyle>,
    /// The style set for what is typed next at this character, until the caret moves.
    next: Option<(usize, CharStyle)>,
    /// The style typed text takes in an empty line.
    base: CharStyle,
    /// The line's parts as they were read, each with the font it is shown as.
    spans: Vec<(TextSpan, FontChoice)>,
    /// A style command was used.
    restyled: bool,
    /// One per character of `text`: where it is in the line as it was read, `None` for
    /// one typed.
    origins: Vec<Option<usize>>,
    /// The line's text as it was read.
    read: Vec<char>,
    /// The looks of its underlines and strike-throughs as read ([`Deco::Read`]).
    looks: Vec<limarepdf_core::Look>,
}

impl Styled {
    /// `text` all in `style`: new text, typed in the inspector's choices.
    pub fn plain(text: &str, style: CharStyle) -> Self {
        let n = text.chars().count();
        Self {
            text: text.to_string(),
            styles: vec![style; n],
            base: style,
            origins: vec![None; n],
            ..Default::default()
        }
    }

    /// Line `o` as it is, each character in the style of its part, with its underlines and
    /// strike-throughs; `font_of` gives the font a part's PDF font is shown as.
    pub fn of(o: &PageObject, font_of: impl Fn(&str) -> FontChoice) -> Self {
        let whole = CharStyle {
            font: font_of(o.font_name.as_deref().unwrap_or("")),
            size: o.font_size.unwrap_or(12.0),
            color: o.fill.unwrap_or([0.0; 3]),
            ..CharStyle::default()
        };
        let text = o.text.clone().unwrap_or_default();
        Self::read(text, &o.spans, &o.decorations, whole, font_of)
    }

    /// A paragraph of page text as it is ([`limarepdf_core::Paragraph`]), each character in
    /// the style of its part, as a line's ([`Self::of`]).
    pub fn of_paragraph(
        para: &limarepdf_core::Paragraph,
        font_of: impl Fn(&str) -> FontChoice,
    ) -> Self {
        let (text, whole) = (para.text.clone(), CharStyle::default());
        Self::read(text, &para.spans, &para.decorations, whole, font_of)
    }

    /// `text` as read, in `spans`, its parts, each character in the style of its part (one
    /// in none in the style of the one before it) and with the decorations over it of
    /// `decorations`; `whole` the style of an empty text's typing when it has no part.
    fn read(
        text: String,
        spans: &[TextSpan],
        decorations: &[Decoration],
        whole: CharStyle,
        font_of: impl Fn(&str) -> FontChoice,
    ) -> Self {
        let n = text.chars().count();
        let spans: Vec<_> = spans
            .iter()
            .map(|s| (s.clone(), font_of(&s.font_name)))
            .collect();
        let mut found = vec![None; n];
        for (i, (s, font)) in spans.iter().enumerate() {
            let style = CharStyle {
                font: *font,
                span: Some(i),
                size: s.font_size,
                color: s.fill.unwrap_or([0.0; 3]),
                rise: s.rise,
                ..CharStyle::default()
            };
            for c in found.iter_mut().take(s.chars.1.min(n)).skip(s.chars.0) {
                *c = Some(style);
            }
        }
        let whole = spans
            .first()
            .map(|(s, font)| CharStyle {
                font: *font,
                span: Some(0),
                size: s.font_size,
                color: s.fill.unwrap_or([0.0; 3]),
                rise: s.rise,
                ..CharStyle::default()
            })
            .unwrap_or(whole);
        // A character in no part takes the style of the one before it.
        let mut last = found.iter().flatten().next().copied().unwrap_or(whole);
        let mut styles: Vec<CharStyle> = found
            .into_iter()
            .map(|s| {
                last = s.unwrap_or(last);
                last
            })
            .collect();
        for (i, d) in decorations.iter().enumerate() {
            for s in styles.iter_mut().take(d.chars.1.min(n)).skip(d.chars.0) {
                *s.deco_mut(d.kind) = Deco::Read(i);
            }
        }
        Self {
            read: text.chars().collect(),
            origins: (0..n).map(Some).collect(),
            text,
            styles,
            next: None,
            base: whole,
            spans,
            restyled: false,
            looks: decorations.iter().map(|d| d.look.clone()).collect(),
        }
    }

    /// Whether a style command was used, so more than the words may have changed.
    pub fn restyled(&self) -> bool {
        self.restyled
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Where each character is in the text as it was read, `None` for one typed.
    pub fn origins(&self) -> &[Option<usize>] {
        &self.origins
    }

    /// Each character's style.
    #[cfg(test)]
    pub fn styles(&self) -> &[CharStyle] {
        &self.styles
    }

    /// Take the text as an editor changed it to `new`, with the caret at character
    /// `caret` when known. Characters removed take their styles with them; those typed
    /// take the style set for the next typing, else that of the first character typed over,
    /// else that of the one before them (after them at the start). Returns whether the
    /// text changed.
    pub fn sync(&mut self, new: &str, caret: Option<usize>) -> bool {
        if new == self.text {
            return false;
        }
        let old: Vec<char> = self.text.chars().collect();
        let now: Vec<char> = new.chars().collect();
        let room = old.len().min(now.len());
        // What is typed ends at the caret, which tells "ab" + "b" typed after the "a"
        // from "b" typed after the "b".
        let mut suffix = old
            .iter()
            .rev()
            .zip(now.iter().rev())
            .take_while(|(a, b)| a == b)
            .count()
            .min(room);
        if let Some(c) = caret {
            suffix = suffix.min(now.len().saturating_sub(c));
        }
        let prefix = old
            .iter()
            .zip(&now)
            .take_while(|(a, b)| a == b)
            .count()
            .min(room - suffix);
        let removed = prefix..old.len() - suffix;
        let typed = match self.next {
            Some((_, s)) => s,
            None if !removed.is_empty() => self.styles[prefix],
            None => self.typing_style(prefix),
        };
        let added = now.len() - suffix - prefix;
        self.origins
            .splice(removed.clone(), std::iter::repeat_n(None, added));
        self.styles
            .splice(removed, std::iter::repeat_n(typed, added));
        if now.is_empty() {
            self.base = typed;
        }
        self.text = new.to_string();
        self.next = None;
        true
    }

    /// Take characters (from, to) out, their styles with them.
    pub fn delete(&mut self, (a, b): (usize, usize)) {
        let mut chars: Vec<char> = self.text.chars().collect();
        chars.drain(a..b);
        let new: String = chars.into_iter().collect();
        // The caret where they were tells which characters went, among the same ones.
        self.sync(&new, Some(a));
    }

    /// The text as an editor has it this frame, `new`, styled as [`Self::sync`] would
    /// style it, for drawing before the caret is known.
    pub fn preview(&self, new: &str) -> Styled {
        let mut s = self.clone();
        s.sync(new, None);
        s
    }

    /// The caret or selection is now `sel` (characters): the style set for the next typing
    /// is forgotten once the caret moves away from where it was set.
    pub fn caret_at(&mut self, sel: (usize, usize)) {
        if self.next.is_some_and(|(at, _)| sel != (at, at)) {
            self.next = None;
        }
    }

    /// The style text typed at character `at` takes.
    fn typing_style(&self, at: usize) -> CharStyle {
        match self.next {
            Some((p, s)) if p == at => s,
            _ => at
                .checked_sub(1)
                .and_then(|i| self.styles.get(i))
                .or(self.styles.get(at))
                .copied()
                .unwrap_or(self.base),
        }
    }

    /// The characters (from, to) a style command with `sel` selected changes: the
    /// selection, else the word the caret is inside; `None` between words or at either end
    /// of one, where it sets what is typed next.
    fn range(&self, sel: (usize, usize)) -> Option<(usize, usize)> {
        let n = self.styles.len();
        let (a, b) = (sel.0.min(sel.1).min(n), sel.0.max(sel.1).min(n));
        if a < b {
            return Some((a, b));
        }
        let (wa, wb) = word_around(&self.text, a);
        (wa < a && a < wb).then_some((wa, wb))
    }

    /// The styles a style command with `sel` selected looks at.
    fn looked_at(&self, sel: (usize, usize)) -> Vec<CharStyle> {
        match self.range(sel) {
            Some((a, b)) => self.styles[a..b].to_vec(),
            None => vec![self.typing_style(sel.0.min(sel.1))],
        }
    }

    /// Change the style of what a style command with `sel` selected changes ([`Self::range`]),
    /// or of what is typed next at the caret.
    fn restyle(&mut self, sel: (usize, usize), f: impl Fn(CharStyle) -> CharStyle) {
        self.restyled = true;
        match self.range(sel) {
            Some((a, b)) => {
                for s in &mut self.styles[a..b] {
                    *s = f(*s);
                }
            }
            None => {
                let at = sel.0.min(sel.1).min(self.styles.len());
                self.next = Some((at, f(self.typing_style(at))));
            }
        }
    }

    /// Bold on or off, by Word's rule: all bold becomes not bold, otherwise all becomes
    /// bold, each character only when its family has the face.
    pub fn bold(&mut self, sel: (usize, usize)) {
        self.switch(sel, true);
    }

    /// Italic on or off, as [`Self::bold`].
    pub fn italic(&mut self, sel: (usize, usize)) {
        self.switch(sel, false);
    }

    fn switch(&mut self, sel: (usize, usize), bold: bool) {
        let all = self.looked_at(sel).iter().all(|s| is_on(s.font, bold));
        self.turn(sel, bold, !all);
    }

    /// Whether Bold (or with `bold` false, Italic) for `sel` changes anything: some
    /// character it would switch has a family with that face.
    pub fn switches(&self, sel: (usize, usize), bold: bool) -> bool {
        let looked = self.looked_at(sel);
        let on = !looked.iter().all(|s| is_on(s.font, bold));
        looked.iter().any(|s| {
            is_on(s.font, bold) != on && page_text::switched(s.font, bold, !bold) != s.font
        })
    }

    /// Bold (or with `bold` false, Italic) turned `on` or off for what a style command
    /// with `sel` selected changes, each character only when its family has the face.
    pub fn turn(&mut self, sel: (usize, usize), bold: bool, on: bool) {
        self.restyle(sel, |mut s| {
            if is_on(s.font, bold) != on {
                s.font = page_text::switched(s.font, bold, !bold);
            }
            s
        });
    }

    /// Style `s` on or off for `sel`, by Word's rule.
    pub fn switch_style(&mut self, sel: (usize, usize), s: Switch) {
        match s {
            Switch::Bold => self.bold(sel),
            Switch::Italic => self.italic(sel),
            Switch::Underline => self.switch_deco(sel, DecoKind::Underline),
            Switch::Strikethrough => self.switch_deco(sel, DecoKind::Strike),
        }
    }

    /// Underline (with `kind` a strike-through, Strikethrough) on or off, by Word's rule:
    /// all of it underlined becomes not underlined, otherwise all of it is. Characters
    /// underlined already keep their underline as it is.
    pub fn switch_deco(&mut self, sel: (usize, usize), kind: DecoKind) {
        let all = self.looked_at(sel).iter().all(|s| s.deco(kind).on());
        self.turn_deco(sel, kind, !all);
    }

    /// Underline (or with `kind` a strike-through, Strikethrough) turned `on` or off for
    /// what a style command with `sel` selected changes.
    pub fn turn_deco(&mut self, sel: (usize, usize), kind: DecoKind, on: bool) {
        self.restyle(sel, |mut s| {
            let d = s.deco_mut(kind);
            match on {
                true if !d.on() => *d = Deco::Font,
                true => {}
                false => *d = Deco::None,
            }
            s
        });
    }

    /// The font family set to `family`, each character in the face nearest its own that
    /// the family has.
    pub fn set_family(&mut self, sel: (usize, usize), family: Family) {
        self.restyle(sel, |mut s| {
            font_list::choose(&mut s.font, family);
            s
        });
    }

    pub fn set_size(&mut self, sel: (usize, usize), size: f32) {
        self.restyle(sel, |s| CharStyle { size, ..s });
    }

    pub fn set_color(&mut self, sel: (usize, usize), color: [f32; 3]) {
        self.restyle(sel, |s| CharStyle { color, ..s });
    }

    /// The font what is typed with `sel` selected goes into: that of the first character
    /// typed over, else the caret's typing style.
    pub fn typing_font(&self, sel: (usize, usize)) -> FontChoice {
        let a = sel.0.min(sel.1);
        match self.styles.get(a) {
            Some(s) if sel.0 != sel.1 => s.font,
            _ => self.typing_style(a).font,
        }
    }

    /// The font `part` (of [`Self::parts`]) is shown as.
    pub fn font_of(&self, part: &TextPart) -> FontChoice {
        match part.font {
            PartFont::Span(i) => self.spans.get(i).map_or(self.base.font, |(_, f)| *f),
            PartFont::Choice(f) => f,
        }
    }

    /// The parts as drawn: [`Self::parts`], or for no text an empty part in the style
    /// typed text will take.
    pub fn drawn_parts(&self) -> Vec<TextPart> {
        let parts = self.parts();
        if !parts.is_empty() {
            return parts;
        }
        let s = self.typing_style(0);
        vec![TextPart {
            text: String::new(),
            font: match self.kept(&s) {
                Some(i) => PartFont::Span(i),
                None => PartFont::Choice(s.font),
            },
            size: s.size,
            color: s.color,
            rise: s.rise,
            from: None,
            origins: Vec::new(),
        }]
    }

    /// Each character's underline and strike-through, as drawn while it is typed (`None` for
    /// neither), in the looks core writes them in ([`Self::decorations`]).
    pub fn drawn_decos(&self) -> Vec<[Option<DrawnDeco>; 2]> {
        let mut out = vec![[None, None]; self.styles.len()];
        for d in self.decorations() {
            let k = match d.kind {
                DecoKind::Underline => 0,
                DecoKind::Strike => 1,
            };
            let drawn = match &d.look {
                Some(l) => DrawnDeco::Look(l.bands().to_vec(), l.colour()),
                None => DrawnDeco::Font,
            };
            for c in out.iter_mut().take(d.chars.1).skip(d.chars.0) {
                c[k] = Some(drawn.clone());
            }
        }
        out
    }

    /// The underlines and strike-throughs over the whole text, as core draws them
    /// ([`Self::decorations_in`]).
    pub fn decorations(&self) -> Vec<Decorated> {
        self.decorations_in(0..self.styles.len())
    }

    /// The underlines and strike-throughs of characters `range`, over them (from its start),
    /// as core draws them: each stretch of characters with one on, in the look of the one
    /// read that they were; one added beside one read, in the same colour, carries on in its
    /// look, one line as a word processor draws it; others at their fonts' places.
    fn decorations_in(&self, range: std::ops::Range<usize>) -> Vec<Decorated> {
        let n = self.styles.len();
        let styles = &self.styles[range.start.min(n)..range.end.min(n)];
        let mut out = Vec::new();
        for kind in [DecoKind::Underline, DecoKind::Strike] {
            let mut i = 0;
            while i < styles.len() {
                if !styles[i].deco(kind).on() {
                    i += 1;
                    continue;
                }
                let mut j = i;
                while j < styles.len() && styles[j].deco(kind).on() {
                    j += 1;
                }
                // Each character's look: its own read one, else that of one read beside it
                // in the stretch, before it or after, when it is in that one's colour.
                let joins = |s: &CharStyle, k: usize| {
                    (self.looks.get(k)).is_some_and(|l| same_color(l.colour(), s.color))
                };
                let mut look: Vec<Option<usize>> = (styles[i..j].iter())
                    .map(|s| match s.deco(kind) {
                        Deco::Read(k) => Some(k),
                        _ => None,
                    })
                    .collect();
                let (mut before, mut after) = (None, None);
                for (c, l) in look.iter_mut().enumerate() {
                    match *l {
                        Some(k) => before = Some(k),
                        None => *l = before.filter(|&k| joins(&styles[i + c], k)),
                    }
                }
                for (c, l) in look.iter_mut().enumerate().rev() {
                    match (*l, styles[i + c].deco(kind)) {
                        (_, Deco::Read(k)) => after = Some(k),
                        (None, _) => *l = after.filter(|&k| joins(&styles[i + c], k)),
                        _ => {}
                    }
                }
                let mut a = 0;
                while a < look.len() {
                    let mut b = a + 1;
                    while b < look.len() && look[b] == look[a] {
                        b += 1;
                    }
                    out.push(Decorated {
                        kind,
                        chars: (i + a, i + b),
                        look: look[a].and_then(|k| self.looks.get(k)).cloned(),
                    });
                    a = b;
                }
                i = j;
            }
        }
        out
    }

    /// The font the line's part `i` is shown as.
    pub fn span_font(&self, i: usize) -> FontChoice {
        self.spans.get(i).map_or(self.base.font, |(_, f)| *f)
    }

    /// The style of the first character a style command with `sel` selected looks at.
    pub fn first(&self, sel: (usize, usize)) -> CharStyle {
        self.looked_at(sel)[0]
    }

    /// The colours of what a style command with `sel` selected looks at, each once, in
    /// order.
    pub fn colors(&self, sel: (usize, usize)) -> Vec<[f32; 3]> {
        let mut out: Vec<[f32; 3]> = Vec::new();
        for s in self.looked_at(sel) {
            if !out.iter().any(|c| same_color(*c, s.color)) {
                out.push(s.color);
            }
        }
        out
    }

    /// The style text typed at the end takes: what new text carries on in.
    pub fn end_style(&self) -> CharStyle {
        self.typing_style(self.styles.len())
    }

    /// What the inspector shows with `sel` selected: the selection's values, or those of
    /// what is typed at the caret.
    pub fn shown(&self, sel: (usize, usize)) -> Shown {
        let (a, b) = (sel.0.min(sel.1), sel.0.max(sel.1));
        let looked = if a < b {
            self.styles[a.min(self.styles.len())..b.min(self.styles.len())].to_vec()
        } else {
            vec![self.typing_style(a)]
        };
        let first = looked.first().copied().unwrap_or(self.base);
        let all = |same: &dyn Fn(&CharStyle) -> bool| looked.iter().all(same);
        Shown {
            font: all(&|s| self.same_font(s, &first)).then_some(first.font),
            size: all(&|s| (s.size - first.size).abs() < 0.01 * first.size.max(0.01))
                .then_some(first.size),
            color: all(&|s| same_color(s.color, first.color)).then_some(first.color),
            bold: all(&|s| s.font.bold),
            italic: all(&|s| s.font.italic),
            underline: all(&|s| s.underline.on()),
            strike: all(&|s| s.strike.on()),
        }
    }

    /// Whether two characters look to be in the same font: two in their parts' own fonts
    /// when those are one font (two subsets of it, say), others when they are the same
    /// font.
    fn same_font(&self, a: &CharStyle, b: &CharStyle) -> bool {
        self.same_font_as(a, self, b)
    }

    /// [`Self::same_font`] for `a` here and `b` in `other`, another line.
    fn same_font_as(&self, a: &CharStyle, other: &Styled, b: &CharStyle) -> bool {
        match (self.kept(a), other.kept(b)) {
            (Some(i), Some(j)) => self.spans[i].0.same_font(&other.spans[j].0),
            (None, None) => a.font == b.font,
            _ => false,
        }
    }

    /// Where each character came from in the line as it was read, for those whose own
    /// shows can be kept ([`TextPart::from`]): runs of characters still as they were read,
    /// cut back to whole words (or to the ends of the line's parts), as a word changed in
    /// part is written again whole. A run's ends part no word as the line was read, nor
    /// as it is now: letters typed onto a word change it.
    fn owned(&self) -> Vec<Option<usize>> {
        let now: Vec<char> = self.text.chars().collect();
        let n = self.origins.len();
        let space = |i: usize| now.get(i).is_some_and(|c| c.is_whitespace());
        let apart = |c: usize| c == 0 || c == n || space(c) || space(c - 1);
        let mut out = vec![None; n];
        let mut i = 0;
        while i < n {
            let Some(o) = self.origins[i] else {
                i += 1;
                continue;
            };
            let mut j = i + 1;
            while j < n && self.origins[j] == Some(o + (j - i)) {
                j += 1;
            }
            let (mut a, mut b) = (o, o + (j - i));
            if !(self.cuttable(a) && apart(i)) {
                a += 1;
                while a < b && !self.cuttable(a) {
                    a += 1;
                }
            }
            if b > a && !(self.cuttable(b) && apart(j)) {
                b -= 1;
                while b > a && !self.cuttable(b) {
                    b -= 1;
                }
            }
            for k in a..b {
                out[i + k - o] = Some(k);
            }
            i = j;
        }
        out
    }

    /// Whether the line as read may be cut at character `at` without parting a word: at
    /// its ends, next to a space, or where one of its parts starts or ends.
    fn cuttable(&self, at: usize) -> bool {
        let space = |i: usize| self.read.get(i).is_some_and(|c| c.is_whitespace());
        at == 0
            || at == self.read.len()
            || space(at)
            || at.checked_sub(1).is_some_and(space)
            || (self.spans.iter()).any(|(s, _)| s.chars.0 == at || s.chars.1 == at)
    }

    /// The part whose own font a character in `s` is written in.
    fn kept(&self, s: &CharStyle) -> Option<usize> {
        s.span
            .filter(|&i| self.spans.get(i).is_some_and(|(_, f)| *f == s.font))
    }

    /// The text in parts of one style each, as core writes it.
    pub fn parts(&self) -> Vec<TextPart> {
        self.parts_in(0..self.styles.len())
    }

    /// The lines of new text to write (Enter starts one), each in parts with its underlines
    /// and strike-throughs over them, with how far its baseline is below the first line's,
    /// in points: each line [`page_text::line_gap`] below the one before, by the two lines'
    /// largest sizes, as they are drawn while typing. Blank lines are left out but keep
    /// their space; spaces ending a line go.
    pub fn lines(&self) -> Vec<(f32, Vec<TextPart>, Vec<Decorated>)> {
        let chars: Vec<char> = self.text.chars().collect();
        let mut out = Vec::new();
        let (mut start, mut dy, mut above) = (0, 0.0, None);
        while start <= chars.len() {
            let end = chars[start..]
                .iter()
                .position(|&c| c == '\n')
                .map_or(chars.len(), |i| start + i);
            // Its largest size, the line break ending it included.
            let size = self.styles[start..(end + 1).min(chars.len())]
                .iter()
                .map(|s| s.size)
                .fold(0.0, f32::max);
            if let Some(a) = above {
                dy += page_text::line_gap(a, size);
            }
            above = Some(size);
            let mut last = end;
            while last > start && chars[last - 1].is_whitespace() {
                last -= 1;
            }
            if last > start {
                let decos = self.decorations_in(start..last);
                out.push((dy, self.parts_in(start..last), decos));
            }
            start = end + 1;
        }
        out
    }

    /// Characters `range` in parts of one style each. Characters in their part's own font
    /// that are still as they were read ([`Self::owned`]) are parts of their own, which
    /// say where they were; in the others, each such character says where it was
    /// ([`TextPart::origins`]), so that it keeps the code it was drawn with.
    fn parts_in(&self, range: std::ops::Range<usize>) -> Vec<TextPart> {
        let owned = self.owned();
        let mut out: Vec<(TextPart, usize)> = Vec::new();
        let chars = (self.text.chars().zip(&self.styles))
            .zip(owned)
            .zip(&self.origins);
        for (((c, s), at), &origin) in chars.skip(range.start).take(range.len()) {
            let (font, from, origin) = match self.kept(s) {
                Some(i) => (PartFont::Span(i), at, origin),
                None => (PartFont::Choice(s.font), None, None),
            };
            let style = (font, s.size, s.color, s.rise);
            match out.last_mut() {
                Some((p, n))
                    if (p.font, p.size, p.color, p.rise) == style
                        && p.from.map(|f| f + *n) == from =>
                {
                    p.text.push(c);
                    p.origins.push(origin);
                    *n += 1;
                }
                _ => out.push((
                    TextPart {
                        text: c.to_string(),
                        font,
                        size: s.size,
                        color: s.color,
                        rise: s.rise,
                        from,
                        origins: vec![origin],
                    },
                    1,
                )),
            }
        }
        // A part with no character from the line as read says so with no origins.
        for (p, _) in &mut out {
            if p.origins.iter().all(Option::is_none) {
                p.origins.clear();
            }
        }
        out.into_iter().map(|(p, _)| p).collect()
    }

    /// Whether this is `other` to the eye: the same text in the same styles.
    pub fn same_as(&self, other: &Styled) -> bool {
        self.text == other.text
            && self.styles.iter().zip(&other.styles).all(|(a, b)| {
                a.font == b.font
                    && self.kept(a) == other.kept(b)
                    && a.size == b.size
                    && same_color(a.color, b.color)
                    && a.rise == b.rise
                    && (a.underline, a.strike) == (b.underline, b.strike)
            })
    }
}

/// Whether font `f` is bold (with `bold` false, italic).
fn is_on(f: FontChoice, bold: bool) -> bool {
    if bold {
        f.bold
    } else {
        f.italic
    }
}

/// Text that the inspector's style controls change: a line with what is selected in it
/// ([`InLine`]), or words selected across lines ([`Across`]).
pub trait Restyle {
    /// What the inspector shows: each value, or `None` where the text mixes them.
    fn shown(&self) -> Shown;
    /// The style of the first character changed.
    fn first(&self) -> CharStyle;
    /// The colours of what is changed, each once, in order.
    fn colors(&self) -> Vec<[f32; 3]>;
    /// Bold on or off by Word's rule ([`Styled::bold`]).
    fn bold(&mut self);
    /// Italic on or off, as [`Self::bold`].
    fn italic(&mut self);
    /// Underline (with `kind` a strike-through, Strikethrough) on or off by Word's rule
    /// ([`Styled::switch_deco`]).
    fn switch_deco(&mut self, kind: DecoKind);
    /// Style `s` on or off by Word's rule.
    fn switch_style(&mut self, s: Switch) {
        match s {
            Switch::Bold => self.bold(),
            Switch::Italic => self.italic(),
            Switch::Underline => self.switch_deco(DecoKind::Underline),
            Switch::Strikethrough => self.switch_deco(DecoKind::Strike),
        }
    }
    fn set_family(&mut self, family: Family);
    fn set_size(&mut self, size: f32);
    fn set_color(&mut self, color: [f32; 3]);
}

/// A line's text with `sel` selected in it: a style command changes what is selected,
/// the word at the caret, or what is typed next ([`Styled`]).
pub struct InLine<'a> {
    pub text: &'a mut Styled,
    pub sel: (usize, usize),
}

impl Restyle for InLine<'_> {
    fn shown(&self) -> Shown {
        self.text.shown(self.sel)
    }

    fn first(&self) -> CharStyle {
        self.text.first(self.sel)
    }

    fn colors(&self) -> Vec<[f32; 3]> {
        self.text.colors(self.sel)
    }

    fn bold(&mut self) {
        self.text.bold(self.sel);
    }

    fn italic(&mut self) {
        self.text.italic(self.sel);
    }

    fn switch_deco(&mut self, kind: DecoKind) {
        self.text.switch_deco(self.sel, kind);
    }

    fn set_family(&mut self, family: Family) {
        self.text.set_family(self.sel, family);
    }

    fn set_size(&mut self, size: f32) {
        self.text.set_size(self.sel, size);
    }

    fn set_color(&mut self, color: [f32; 3]) {
        self.text.set_color(self.sel, color);
    }
}

/// Words selected across lines, as the read tool selects them: each line's text, and the
/// characters selected in it (from, to; never empty). Style commands treat them as one
/// selection, as a word processor treats a selection across paragraphs.
#[derive(Clone, Debug, Default)]
pub struct Across {
    pub lines: Vec<(Styled, Vec<(usize, usize)>)>,
}

impl Across {
    /// Each selected character's line and style.
    fn each(&self) -> impl Iterator<Item = (&Styled, &CharStyle)> {
        (self.lines.iter()).flat_map(|(t, ranges)| {
            ranges
                .iter()
                .flat_map(move |&(a, b)| &t.styles[a..b])
                .map(move |s| (t, s))
        })
    }

    /// Change each selected range of each line with `f`.
    fn each_range(&mut self, f: impl Fn(&mut Styled, (usize, usize))) {
        for (t, ranges) in &mut self.lines {
            for &r in ranges.iter() {
                f(t, r);
            }
        }
    }

    fn switch(&mut self, bold: bool) {
        let all = self.each().all(|(_, s)| is_on(s.font, bold));
        self.each_range(|t, r| t.turn(r, bold, !all));
    }

    fn switch_lines(&mut self, kind: DecoKind) {
        let all = self.each().all(|(_, s)| s.deco(kind).on());
        self.each_range(|t, r| t.turn_deco(r, kind, !all));
    }

    /// Take the selected characters out of each line, as Delete takes a selection out of
    /// a word processor's text: where that would leave two spaces together, or one at the
    /// line's start or end, a space beside them goes too (as Word's smart cut has it).
    /// Nothing is selected after.
    pub fn delete(&mut self) {
        for (t, ranges) in &mut self.lines {
            for (a, b) in std::mem::take(ranges).into_iter().rev() {
                let chars: Vec<char> = t.text().chars().collect();
                let space = |i: Option<usize>| {
                    i.and_then(|i| chars.get(i))
                        .is_some_and(|c| c.is_whitespace())
                };
                let (before, after) = (space(a.checked_sub(1)), space(Some(b)));
                let range = match (a == 0, b == chars.len()) {
                    _ if before && after => (a, b + 1),
                    (true, _) if after => (a, b + 1),
                    (_, true) if before => (a - 1, b),
                    _ => (a, b),
                };
                t.delete(range);
            }
        }
    }
}

impl Restyle for Across {
    fn shown(&self) -> Shown {
        let Some((t0, first)) = self.each().next() else {
            return Shown {
                font: None,
                size: None,
                color: None,
                bold: false,
                italic: false,
                underline: false,
                strike: false,
            };
        };
        let all = |same: &dyn Fn(&Styled, &CharStyle) -> bool| self.each().all(|(t, s)| same(t, s));
        Shown {
            font: all(&|t, s| t.same_font_as(s, t0, first)).then_some(first.font),
            size: all(&|_, s| (s.size - first.size).abs() < 0.01 * first.size.max(0.01))
                .then_some(first.size),
            color: all(&|_, s| same_color(s.color, first.color)).then_some(first.color),
            bold: all(&|_, s| s.font.bold),
            italic: all(&|_, s| s.font.italic),
            underline: all(&|_, s| s.underline.on()),
            strike: all(&|_, s| s.strike.on()),
        }
    }

    fn first(&self) -> CharStyle {
        self.each().next().map(|(_, s)| *s).unwrap_or_default()
    }

    fn colors(&self) -> Vec<[f32; 3]> {
        let mut out: Vec<[f32; 3]> = Vec::new();
        for (_, s) in self.each() {
            if !out.iter().any(|c| same_color(*c, s.color)) {
                out.push(s.color);
            }
        }
        out
    }

    fn bold(&mut self) {
        self.switch(true);
    }

    fn italic(&mut self) {
        self.switch(false);
    }

    fn switch_deco(&mut self, kind: DecoKind) {
        self.switch_lines(kind);
    }

    fn set_family(&mut self, family: Family) {
        self.each_range(|t, r| t.set_family(r, family));
    }

    fn set_size(&mut self, size: f32) {
        self.each_range(|t, r| t.set_size(r, size));
    }

    fn set_color(&mut self, color: [f32; 3]) {
        self.each_range(|t, r| t.set_color(r, color));
    }
}

/// Typing within this many seconds of the last, where it left the caret, joins its undo
/// step, as text editors group typing.
const JOIN: f64 = 1.0;
/// The most steps kept.
const STEPS: usize = 100;

/// Undo and redo inside a line being typed (the design, section 6.5): typing and style
/// changes in order. It watches the text once a frame ([`Self::observe`]): typing joins
/// the step before it as text editors join it, and each style change is a step of its own,
/// changes made while a list or colour picker is open joining into one. For a paragraph, it
/// watches its frame's edges too ([`Self::observe_edges`]): a drag of an edge is a step, as
/// Word undoes a resize, and moves by the arrow keys close together one; for a paragraph or
/// new text its alignment ([`Self::observe_align`]), each change a step, as Word undoes one;
/// and for a paragraph its indents and spacing ([`Self::observe_format`]), each change a
/// step, a drag of a ruler's marker one.
#[derive(Clone, Debug, Default)]
pub struct History {
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// The text when last watched, and the selection then.
    last: Styled,
    sel: (usize, usize),
    /// A paragraph's frame's left and right edges when last watched; `None` for other text.
    edges: Option<(f32, f32)>,
    /// A paragraph's or new text's alignment when last watched; `None` for other text.
    align: Option<TextAlign>,
    /// A paragraph's indents and spacing when last watched; `None` for other text.
    format: Option<ParagraphFormat>,
    /// The last change of them was by a drag still under way.
    formatting: bool,
    /// The last change was typing, at this time, leaving the caret here.
    typing: Option<(f64, usize)>,
    /// The last change was a style change not yet finished.
    styling: bool,
    /// The last change moved the frame's edges, at this time, by a drag still under way
    /// (`true`) or by a key.
    moving: Option<(f64, bool)>,
}

/// What a step takes the text back or forward to.
#[derive(Clone, Debug)]
struct Step {
    text: Styled,
    edges: Option<(f32, f32)>,
    align: Option<TextAlign>,
    format: Option<ParagraphFormat>,
    sel: (usize, usize),
}

/// What of a paragraph's frame a step takes back or forward besides its text.
type Framing = (
    Option<(f32, f32)>,
    Option<TextAlign>,
    Option<ParagraphFormat>,
);

impl History {
    /// Nothing to undo yet in `text`.
    pub fn new(text: &Styled) -> Self {
        Self {
            last: text.clone(),
            ..Default::default()
        }
    }

    /// Nothing to undo yet in new text's `text`, its lines aligned among themselves as `align`
    /// says, which changes as a step of its own ([`Self::observe_align`]).
    pub fn aligned(text: &Styled, align: TextAlign) -> Self {
        Self {
            align: Some(align),
            ..Self::new(text)
        }
    }

    /// Nothing to undo yet in a paragraph's `text` set between its frame's `edges`, aligned
    /// as `align` says and indented and spaced as `format` does.
    pub fn with_frame(
        text: &Styled,
        edges: (f32, f32),
        align: TextAlign,
        format: ParagraphFormat,
    ) -> Self {
        Self {
            edges: Some(edges),
            align: Some(align),
            format: Some(format),
            ..Self::new(text)
        }
    }

    /// The paragraph's frame's edges as the last step taken back or forward left them.
    pub fn edges(&self) -> Option<(f32, f32)> {
        self.edges
    }

    /// The paragraph's alignment as the last step taken back or forward left it.
    pub fn align(&self) -> Option<TextAlign> {
        self.align
    }

    /// The paragraph's indents and spacing as the last step taken back or forward left
    /// them.
    pub fn format(&self) -> Option<ParagraphFormat> {
        self.format
    }

    /// Watch a paragraph's indents and spacing this frame, a ruler's marker being dragged
    /// when `dragging`: a change since the last frame is a step to undo of its own, unless
    /// it carries on the drag before.
    pub fn observe_format(&mut self, format: ParagraphFormat, dragging: bool) {
        if self.format == Some(format) {
            self.formatting &= dragging;
            return;
        }
        if !(self.formatting && dragging) {
            self.push(self.sel);
        }
        self.formatting = dragging;
        self.typing = None;
        self.styling = false;
        self.moving = None;
        self.format = Some(format);
        self.redo.clear();
    }

    /// Watch a paragraph's alignment this frame: a change since the last frame is a step to
    /// undo of its own.
    pub fn observe_align(&mut self, align: TextAlign) {
        if self.align == Some(align) {
            return;
        }
        self.push(self.sel);
        self.typing = None;
        self.styling = false;
        self.moving = None;
        self.align = Some(align);
        self.redo.clear();
    }

    /// Watch a paragraph's frame's `edges` this frame, at time `now`, one of them being
    /// dragged when `dragging`: a move since the last frame becomes a step to undo, unless it
    /// carries on the drag before or, by a key, the key moves before it within the pause
    /// typing joins over.
    pub fn observe_edges(&mut self, edges: (f32, f32), now: f64, dragging: bool) {
        if self.edges == Some(edges) {
            // A drag that ended: the next move is a step of its own.
            if self.moving.is_some_and(|(_, drag)| drag) && !dragging {
                self.moving = None;
            }
            return;
        }
        let joins = self.moving.is_some_and(|(at, drag)| match dragging {
            true => drag,
            false => !drag && now - at < JOIN,
        });
        if !joins {
            self.push(self.sel);
        }
        self.moving = Some((now, dragging));
        self.typing = None;
        self.styling = false;
        self.edges = Some(edges);
        self.redo.clear();
    }

    /// Watch `text` this frame, at time `now`, with `sel` selected when known: a change
    /// since the last frame becomes a step to undo, unless it carries on the one before.
    /// `settled` says no list, picker or button is in use.
    pub fn observe(&mut self, text: &Styled, sel: Option<(usize, usize)>, now: f64, settled: bool) {
        let before = self.sel;
        self.sel = sel.unwrap_or(before);
        if text.text != self.last.text {
            let joins = self
                .typing
                .is_some_and(|(at, caret)| now - at < JOIN && before == (caret, caret));
            if !joins {
                self.push(before);
            }
            self.typing = Some((now, self.sel.1));
            self.styling = false;
        } else if !text.same_as(&self.last) {
            if !self.styling {
                self.push(before);
            }
            self.typing = None;
            self.styling = !settled;
        } else {
            self.styling &= !settled;
            return;
        }
        self.moving = None;
        self.last = text.clone();
        self.redo.clear();
    }

    /// The text when last watched becomes a step to undo, with the selection `sel`.
    fn push(&mut self, sel: (usize, usize)) {
        let mut was = self.last.clone();
        was.next = None;
        self.undo.push(Step {
            text: was,
            edges: self.edges,
            align: self.align,
            format: self.format,
            sel,
        });
        if self.undo.len() > STEPS {
            self.undo.remove(0);
        }
    }

    /// Whether there is a step to take back.
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Whether there is a step taken back to redo.
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Take `text` back a step: returns the selection it had then, or `None` with nothing
    /// to undo. A paragraph's frame's edges, alignment, indents and spacing go back with it
    /// ([`Self::edges`], [`Self::align`], [`Self::format`]).
    pub fn undo(&mut self, text: &mut Styled) -> Option<(usize, usize)> {
        let was = self.undo.pop()?;
        self.redo.push(Step {
            text: std::mem::replace(text, was.text),
            edges: self.edges,
            align: self.align,
            format: self.format,
            sel: self.sel,
        });
        Some(self.went_to(text, (was.edges, was.align, was.format), was.sel))
    }

    /// Take `text` forward a step undone: returns the selection it had then.
    pub fn redo(&mut self, text: &mut Styled) -> Option<(usize, usize)> {
        let next = self.redo.pop()?;
        self.undo.push(Step {
            text: std::mem::replace(text, next.text),
            edges: self.edges,
            align: self.align,
            format: self.format,
            sel: self.sel,
        });
        Some(self.went_to(text, (next.edges, next.align, next.format), next.sel))
    }

    /// `text` is now a step taken back or forward, a paragraph set between `edges`, aligned
    /// as `align` says and indented and spaced as `format` does, with `sel` selected.
    fn went_to(
        &mut self,
        text: &Styled,
        (edges, align, format): Framing,
        sel: (usize, usize),
    ) -> (usize, usize) {
        self.last = text.clone();
        self.edges = edges;
        self.align = align;
        self.format = format;
        self.sel = sel;
        self.typing = None;
        self.styling = false;
        self.moving = None;
        self.formatting = false;
        sel
    }
}

#[cfg(test)]
mod tests;
