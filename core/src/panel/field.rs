//! A line of text being edited.

#[derive(Clone, Default, Debug)]
pub struct Field {
    chars: Vec<char>,
    /// Where typing goes, counted in characters.
    caret: usize,
    /// The other end of what is selected; at the caret when nothing is.
    mark: usize,
}

/// Longer than any code; what is pasted beyond it is cut.
const LONGEST: usize = 64;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    Left,
    Right,
    Home,
    End,
}

impl Field {
    /// `text`, all of it selected.
    pub fn new(text: &str) -> Field {
        let chars: Vec<char> = text.chars().collect();
        Field { caret: chars.len(), mark: 0, chars }
    }

    pub fn text(&self) -> String {
        self.chars.iter().collect()
    }

    pub fn caret(&self) -> usize {
        self.caret
    }

    /// The first selected character and the one after the last.
    pub fn selection(&self) -> (usize, usize) {
        (self.caret.min(self.mark), self.caret.max(self.mark))
    }

    pub fn selected(&self) -> String {
        let (a, b) = self.selection();
        self.chars[a..b].iter().collect()
    }

    /// Puts the caret before character `at`; `extend` keeps the selection's other end.
    pub fn place(&mut self, at: usize, extend: bool) {
        self.caret = at.min(self.chars.len());
        if !extend {
            self.mark = self.caret;
        }
    }

    pub fn select_all(&mut self) {
        self.mark = 0;
        self.caret = self.chars.len();
    }

    pub fn step(&mut self, step: Step, extend: bool) {
        let (a, b) = self.selection();
        let to = match step {
            // without Shift an arrow leaves the selection at its end on that side
            Step::Left if a != b && !extend => a,
            Step::Right if a != b && !extend => b,
            Step::Left => self.caret.saturating_sub(1),
            Step::Right => self.caret + 1,
            Step::Home => 0,
            Step::End => self.chars.len(),
        };
        self.place(to, extend);
    }

    /// Types over the selection. Line breaks and other controls are left out.
    pub fn insert(&mut self, text: &str) {
        self.cut();
        let room = LONGEST.saturating_sub(self.chars.len());
        let new: Vec<char> = text.chars().filter(|c| !c.is_control()).take(room).collect();
        let to = self.caret + new.len();
        self.chars.splice(self.caret..self.caret, new);
        self.place(to, false);
    }

    /// Takes the selection out and gives it.
    pub fn cut(&mut self) -> String {
        let (a, b) = self.selection();
        let out = self.chars.drain(a..b).collect();
        self.place(a, false);
        out
    }

    /// Backspace, or with `forward` Delete.
    pub fn delete(&mut self, forward: bool) {
        if self.caret == self.mark {
            self.step(if forward { Step::Right } else { Step::Left }, true);
        }
        self.cut();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_replaces_what_is_selected() {
        let mut f = Field::new("#3A7BD5");
        assert_eq!(f.selected(), "#3A7BD5");
        f.insert("#é\n1");
        assert_eq!((f.text().as_str(), f.caret()), ("#é1", 3));
        f.step(Step::Left, false);
        f.insert("x");
        assert_eq!(f.text(), "#éx1");
    }

    #[test]
    fn the_caret_stays_within_the_text() {
        let mut f = Field::new("ab");
        f.step(Step::Left, false);
        assert_eq!(f.caret(), 0);
        f.step(Step::Left, false);
        f.delete(false);
        assert_eq!((f.text().as_str(), f.caret()), ("ab", 0));
        f.step(Step::End, false);
        f.step(Step::Right, false);
        f.delete(true);
        assert_eq!((f.text().as_str(), f.caret()), ("ab", 2));
        f.delete(false);
        assert_eq!(f.text(), "a");
        f.place(99, false);
        assert_eq!(f.caret(), 1);
    }

    #[test]
    fn a_selection_grows_from_where_it_began() {
        let mut f = Field::new("abcd");
        f.place(1, false);
        f.step(Step::Right, true);
        f.step(Step::Right, true);
        assert_eq!(f.selected(), "bc");
        f.step(Step::Home, true);
        assert_eq!(f.selected(), "a");
        f.step(Step::Right, false);
        assert_eq!((f.selected().as_str(), f.caret()), ("", 1));
        f.select_all();
        assert_eq!(f.cut(), "abcd");
        assert_eq!(f.text(), "");
    }

    #[test]
    fn a_long_paste_is_cut() {
        let mut f = Field::default();
        f.insert(&"x".repeat(10_000));
        assert_eq!(f.text().len(), LONGEST);
    }
}
