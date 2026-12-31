//! Where a line of text may be broken: at spaces and, in Chinese, between characters, except before closing and
//! after opening punctuation.

/// Characters set solid, one per square: ideographs, their punctuation and the full-width forms.
pub fn is_wide(c: char) -> bool {
    matches!(c, '\u{2e80}'..='\u{303f}' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{ff00}'..='\u{ff60}')
}

/// Whether a line may end after `prev` and the next one start with `next` (no space between them).
fn break_between(prev: char, next: char) -> bool {
    const CLOSING: &str = "、。，．：；？！）》〉」』】〕…—·～,.:;?!)]}>%";
    const OPENING: &str = "（《〈「『【〔([{<";
    // Straight quotes open and close alike, so they stay with both neighbours.
    const QUOTES: &str = "\"'“”‘’";
    (is_wide(prev) || is_wide(next)) && !CLOSING.contains(next) && !OPENING.contains(prev) && !QUOTES.contains(prev) && !QUOTES.contains(next)
}

/// The pieces a text may be broken into, each with whether a space comes before it.
pub fn pieces(text: &str) -> Vec<(bool, &str)> {
    let mut out = Vec::new();
    for (i, word) in text.split(' ').enumerate() {
        let (mut start, mut space) = (0, i > 0);
        let mut prev = None;
        for (at, c) in word.char_indices() {
            if prev.is_some_and(|p| break_between(p, c)) {
                out.push((space, &word[start..at]));
                (start, space) = (at, false);
            }
            prev = Some(c);
        }
        out.push((space, &word[start..]));
    }
    out
}

/// Splits a text into lines no wider than `width`, as `measure` sees them. A piece wider than that gets its own line.
pub fn wrap(text: &str, width: f32, measure: impl Fn(&str) -> f32) -> Vec<String> {
    let mut out = Vec::new();
    let mut line = String::new();
    for (space, piece) in pieces(text) {
        let candidate = if line.is_empty() { piece.to_string() } else { format!("{line}{}{piece}", if space { " " } else { "" }) };
        if !line.is_empty() && measure(&candidate) > width {
            out.push(std::mem::replace(&mut line, piece.to_string()));
        } else {
            line = candidate;
        }
    }
    out.push(line);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str, width: usize) -> Vec<String> {
        wrap(text, width as f32, |s| s.chars().map(|c| if is_wide(c) { 2.0 } else { 1.0 }).sum())
    }

    #[test]
    fn latin_text_breaks_only_at_spaces() {
        assert_eq!(lines("one two three", 7), ["one two", "three"]);
        assert_eq!(lines("unbreakable", 4), ["unbreakable"]);
        assert_eq!(lines("Привіт, Гаррі", 8), ["Привіт,", "Гаррі"]);
        assert_eq!(pieces("a  b"), [(false, "a"), (true, ""), (true, "b")]);
        assert_eq!(pieces(""), [(false, "")]);
    }

    #[test]
    fn chinese_breaks_between_characters() {
        assert_eq!(lines("哈利波特来了", 6), ["哈利波", "特来了"]);
    }

    #[test]
    fn punctuation_does_not_start_or_end_a_line() {
        assert_eq!(lines("哈利波特，来了", 8), ["哈利波", "特，来了"]);
        assert_eq!(lines("请看（这里）吧", 6), ["请看", "（这", "里）吧"]);
        assert_eq!(lines("等等……好", 4), ["等", "等……", "好"]);
        assert_eq!(lines("他说\"你好\"", 4), ["他", "说\"你", "好\""]);
    }

    #[test]
    fn a_latin_word_in_chinese_stays_whole() {
        assert_eq!(lines("施展Lumos咒语", 7), ["施展", "Lumos咒", "语"]);
        assert_eq!(lines("按 Esc 键退出", 6), ["按 Esc", "键退出"]);
    }
}
