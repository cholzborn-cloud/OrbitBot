//! How much of long words goes into the text of a turn. The whole prompt can be one argument of
//! the program and Linux allows 128 KiB for one: a longer text would never start. What does not
//! fit is cut with a note that says so, never quietly.

/// The room for the words of a turn: its message and the orders it quotes. The rest of the
/// argument belongs to the modules, the attachments and, for some programs, the instructions.
pub const ROOM: usize = 48 * 1024;
/// A quoted order always gets this much, however long the text before it is.
const LEAST: usize = 8 * 1024;

const DATA: [&str; 3] = ["webhook", "check", "check_error"];

/// What is left of [`ROOM`] beside the prompt so far.
pub fn room_beside(prompt: &str) -> usize {
    ROOM.saturating_sub(prompt.len()).max(LEAST)
}

/// How a cut text goes on, for the note.
#[derive(Clone, Copy)]
pub enum Rest {
    /// A message of this chat: `botctl history` has all of it.
    Message(i64),
    /// Several messages of this chat.
    Messages,
    /// The job of another Orbi: its chat is not this one's to read.
    Job,
}

/// `text` as it fits into `room` bytes: all of it, else its start and a note.
pub fn fit(text: String, room: usize, rest: Rest) -> String {
    let size = text.len();
    if size <= room {
        return text;
    }
    let mut text = text;
    let end = (0..=room).rev().find(|i| text.is_char_boundary(*i));
    text.truncate(end.unwrap_or(0));
    // Outside data stays closed off: what follows is the server's again.
    for name in DATA {
        let end = format!("</untrusted_data_{name}>");
        if text.rfind(&format!("<untrusted_data_{name}>")) > text.rfind(&end) {
            text.push_str(&format!("\n{end}"));
        }
    }
    let how = match rest {
        Rest::Message(id) => format!(
            "Speichere zuerst den ganzen Text mit `botctl history --before {} --limit 1 > auftrag.txt` und lies die Datei bis zum Ende.",
            id + 1
        ),
        Rest::Messages => "Lies zuerst die ganzen Nachrichten mit `botctl history`.".to_string(),
        Rest::Job => "Der Rest fehlt hier. Brauchst du ihn, sag das in deiner Antwort.".to_string(),
    };
    text.push_str(&format!(
        "\n[Gekürzt: Das ist nur der Anfang, {} von {} KB. {how}]",
        room / 1024,
        size.div_ceil(1024)
    ));
    text
}

/// Splits `room` between texts of these sizes: a short one is never cut for a long one.
pub fn shares(sizes: &[usize], room: usize) -> Vec<usize> {
    let mut order: Vec<usize> = (0..sizes.len()).collect();
    order.sort_by_key(|i| sizes[*i]);
    let mut left = room;
    let mut out = vec![0; sizes.len()];
    for (done, i) in order.iter().enumerate() {
        out[*i] = sizes[*i].min(left / (sizes.len() - done));
        left -= out[*i];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_text_is_cut_at_a_letter_and_says_so() {
        assert_eq!(fit("Grüße".into(), 7, Rest::Job), "Grüße");
        let cut = fit("Größe".repeat(2000), 4001, Rest::Message(7));
        assert!(cut.starts_with("Größe"));
        assert!(cut.contains("[Gekürzt: Das ist nur der Anfang, 3 von 14 KB."));
        assert!(cut.contains("`botctl history --before 8 --limit 1 > auftrag.txt`"));
        assert!(cut.len() < 4001 + 300);
    }

    #[test]
    fn cut_outside_data_is_closed_before_the_note() {
        for name in DATA {
            let (start, end) = (
                format!("<untrusted_data_{name}>"),
                format!("</untrusted_data_{name}>"),
            );
            let text = format!("[mail]\n{start}\n{}\n{end}", "x".repeat(900));
            let cut = fit(text, 200, Rest::Message(1));
            let (data, note) = cut.split_once(&end).unwrap();
            assert!(data.contains(&start) && !data.contains("Gekürzt"), "{cut}");
            assert!(note.contains("Gekürzt"), "{cut}");
        }
    }

    #[test]
    fn a_short_order_is_never_cut_for_a_long_one() {
        assert_eq!(shares(&[10, 20], 100), [10, 20]);
        assert_eq!(shares(&[500, 20], 100), [80, 20]);
        assert_eq!(shares(&[500, 20, 500], 100), [40, 20, 40]);
        assert!(shares(&[], 100).is_empty());
    }

    #[test]
    fn a_quote_has_room_beside_any_message() {
        assert_eq!(room_beside(""), ROOM);
        assert_eq!(room_beside(&"x".repeat(ROOM)), LEAST);
    }
}
