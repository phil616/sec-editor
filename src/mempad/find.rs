use ropey::Rope;
use winc_core::Selection;

#[derive(Default)]
pub struct Find {
    pub query: String,
    pub current: usize,
    pub total: usize,
}

#[derive(Clone, Copy)]
pub enum Step {
    FromCaret,
    Next,
    Previous,
}

impl Find {
    pub fn select(&mut self, text: &Rope, selection: Selection, step: Step) -> Option<Selection> {
        self.current = 0;
        self.total = 0;
        let needle: Vec<char> = self.query.chars().collect();
        if needle.is_empty() {
            return None;
        }

        // Match across rope chunks, retaining the prefix so overlaps are included.
        let mut prefix = vec![0; needle.len()];
        let mut matched = 0;
        for i in 1..needle.len() {
            while matched > 0 && needle[matched] != needle[i] {
                matched = prefix[matched - 1];
            }
            if needle[matched] == needle[i] {
                matched += 1;
            }
            prefix[i] = matched;
        }

        let mut first = None;
        let mut last = None;
        let mut choice = None;
        let from = selection.from();
        matched = 0;
        for (i, c) in text.chars().enumerate() {
            while matched > 0 && needle[matched] != c {
                matched = prefix[matched - 1];
            }
            if needle[matched] == c {
                matched += 1;
            }
            if matched != needle.len() {
                continue;
            }
            matched = prefix[matched - 1];
            self.total += 1;
            let start = i + 1 - needle.len();
            let result = (start, self.total);
            first.get_or_insert(result);
            last = Some(result);
            let choose = match step {
                Step::FromCaret => choice.is_none() && start >= from,
                Step::Next => choice.is_none() && start > from,
                Step::Previous => start < from,
            };
            if choose {
                choice = Some(result);
            }
        }

        let (start, number) = choice.or(match step {
            Step::Previous => last,
            _ => first,
        })?;
        self.current = number;
        Some(Selection::new(start, start + needle.len()))
    }
}
