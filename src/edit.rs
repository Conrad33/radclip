//! A one-line text box's contents: typing, the caret and the selection.

#[derive(Default, Clone, Debug, PartialEq)]
pub struct Edit {
    text: Vec<char>,
    caret: usize,
    anchor: usize,
}

impl Edit {
    pub fn text(&self) -> String {
        self.text.iter().collect()
    }
    pub fn set(&mut self, s: &str) {
        self.text = s.chars().collect();
        self.caret = self.text.len();
        self.anchor = self.caret;
    }
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }
    /// The selection, start first.
    pub fn range(&self) -> (usize, usize) {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }
    pub fn caret(&self) -> usize {
        self.caret
    }
    pub fn selected(&self) -> String {
        let (a, b) = self.range();
        self.text[a..b].iter().collect()
    }
    pub fn before(&self, n: usize) -> String {
        self.text[..n.min(self.text.len())].iter().collect()
    }
    pub fn all(&mut self) {
        (self.anchor, self.caret) = (0, self.text.len());
    }
    /// Replaces the selection.
    pub fn put(&mut self, s: &str) {
        let (a, b) = self.range();
        let new: Vec<char> = s.chars().filter(|c| !c.is_control()).collect();
        let n = new.len();
        self.text.splice(a..b, new);
        self.caret = a + n;
        self.anchor = self.caret;
    }
    /// Deletes the selection, or one character (a word with `word`) in a direction.
    pub fn delete(&mut self, dir: i32, word: bool) {
        if self.caret == self.anchor {
            self.step(dir, true, word);
        }
        self.put("");
    }
    pub fn go(&mut self, to: usize, select: bool) {
        self.caret = to.min(self.text.len());
        if !select {
            self.anchor = self.caret;
        }
    }
    pub fn end(&mut self, select: bool) {
        self.go(self.text.len(), select);
    }
    pub fn step(&mut self, dir: i32, select: bool, word: bool) {
        let (a, b) = self.range();
        if a != b && !select {
            return self.go(if dir < 0 { a } else { b }, false);
        }
        let mut i = self.caret;
        loop {
            if (dir < 0 && i == 0) || (dir > 0 && i >= self.text.len()) {
                break;
            }
            i = if dir < 0 { i - 1 } else { i + 1 };
            let edge = i == 0 || i >= self.text.len() || (self.text[i - 1] == ' ' && self.text[i] != ' ');
            if !word || edge {
                break;
            }
        }
        self.go(i, select);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_selecting_and_deleting() {
        let mut e = Edit::default();
        e.put("hello wide\tworld");
        assert_eq!(e.text(), "hello wideworld");
        e.delete(-1, true);
        assert_eq!(e.text(), "hello ");
        e.all();
        assert_eq!(e.selected(), "hello ");
        e.put("né");
        e.step(-1, false, false);
        e.put("x");
        assert_eq!((e.text().as_str(), e.caret()), ("nxé", 2));
        e.go(0, false);
        e.delete(1, false);
        e.end(true);
        assert_eq!(e.selected(), "xé");
        e.step(-1, false, false);
        assert_eq!(e.range(), (0, 0));
    }
}
