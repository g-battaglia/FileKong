//! Finder-style shortening: a long name loses its middle, never its extension.
use std::borrow::Cow;

/// Estimated advance in ems, a little above San Francisco so the result never overflows.
fn advance(letter: char) -> f32 {
    match letter {
        ' ' | 'i' | 'j' | 'l' | 'I' | '.' | ',' | ':' | ';' | '\'' | '|' | '!' => 0.27,
        'f' | 'r' | 't' | '(' | ')' | '[' | ']' | '/' => 0.33,
        'm' | 'w' | 'M' | 'W' | '@' | '%' => 0.9,
        '…' => 0.6,
        _ if letter.is_ascii_uppercase() || letter.is_ascii_digit() => 0.65,
        _ if letter.is_ascii() => 0.54,
        _ if letter.is_alphabetic() && letter < '\u{0250}' => 0.65,
        _ => 1.05,
    }
}

/// Fits a name into a width in logical pixels, without shaping text on every frame.
pub(super) fn fit(name: &str, width: f32, size: f32) -> Cow<'_, str> {
    let room = width / size;
    if name.chars().map(advance).sum::<f32>() <= room {
        return Cow::Borrowed(name);
    }
    let budget = (room - advance('…')).max(0.);
    // Two fifths go to the end, where the extension and the distinguishing number are.
    let take = |letters: &mut dyn Iterator<Item = char>, limit: f32| {
        let mut used = 0.;
        letters
            .take_while(|letter| {
                used += advance(*letter);
                used <= limit
            })
            .collect::<Vec<_>>()
    };
    let head = take(&mut name.chars(), budget * 0.6);
    let tail = take(&mut name.chars().rev(), budget * 0.4);
    Cow::Owned(
        head.into_iter()
            .chain(['…'])
            .chain(tail.into_iter().rev())
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    /// Short names are untouched; long ones keep both ends at any width.
    fn keeps_extension() {
        assert_eq!(fit("Note.txt", 200., 14.), "Note.txt");
        let long = "Lezione.di.geografia.sulle.Dolomiti.orientali.Registrazione.2026.mkv";
        let short = fit(long, 260., 14.);
        assert!(short.starts_with("Lezione") && short.ends_with(".mkv") && short.contains('…'));
        assert!(short.chars().count() < long.chars().count());
        assert_eq!(fit("però è lunghissimo", 0., 14.), "…");
    }
}
