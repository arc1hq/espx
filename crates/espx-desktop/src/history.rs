pub const LIMIT: usize = 100;

pub struct History<T> {
    back: Vec<T>,
    forward: Vec<T>,
}

impl<T> Default for History<T> {
    fn default() -> History<T> {
        History {
            back: Vec::new(),
            forward: Vec::new(),
        }
    }
}

impl<T: Clone + PartialEq> History<T> {
    pub fn visit(&mut self, left: T) {
        if self.back.last() != Some(&left) {
            self.back.push(left);
        }
        if self.back.len() > LIMIT {
            self.back.remove(0);
        }
        self.forward.clear();
    }

    pub fn back(&mut self, current: &T, valid: impl Fn(&T) -> bool) -> Option<T> {
        let page = take(&mut self.back, current, valid)?;
        self.forward.push(current.clone());
        Some(page)
    }

    pub fn forward(&mut self, current: &T, valid: impl Fn(&T) -> bool) -> Option<T> {
        let page = take(&mut self.forward, current, valid)?;
        self.back.push(current.clone());
        Some(page)
    }

    pub fn can_go_back(&self, current: &T, valid: impl Fn(&T) -> bool) -> bool {
        self.back.iter().any(|page| page != current && valid(page))
    }

    pub fn can_go_forward(&self, current: &T, valid: impl Fn(&T) -> bool) -> bool {
        self.forward
            .iter()
            .any(|page| page != current && valid(page))
    }
}

fn take<T: PartialEq>(stack: &mut Vec<T>, current: &T, valid: impl Fn(&T) -> bool) -> Option<T> {
    while let Some(page) = stack.pop() {
        if page != *current && valid(&page) {
            return Some(page);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn always(_: &&str) -> bool {
        true
    }

    #[test]
    fn back_and_forward_retrace_the_visits() {
        let mut history = History::default();
        history.visit("home");
        history.visit("toolchain");
        assert_eq!(history.back(&"agents", always), Some("toolchain"));
        assert_eq!(history.back(&"toolchain", always), Some("home"));
        assert_eq!(history.back(&"home", always), None);
        assert_eq!(history.forward(&"home", always), Some("toolchain"));
        assert_eq!(history.forward(&"toolchain", always), Some("agents"));
        assert_eq!(history.forward(&"agents", always), None);
    }

    #[test]
    fn a_visit_clears_the_forward_stack() {
        let mut history = History::default();
        history.visit("home");
        assert_eq!(history.back(&"toolchain", always), Some("home"));
        assert!(history.can_go_forward(&"home", always));
        history.visit("home");
        assert!(!history.can_go_forward(&"agents", always));
    }

    #[test]
    fn pages_that_are_gone_are_skipped() {
        let mut history = History::default();
        history.visit("home");
        history.visit("closed");
        history.visit("home");
        let valid = |page: &&str| *page != "closed";
        assert!(history.can_go_back(&"agents", valid));
        assert_eq!(history.back(&"agents", valid), Some("home"));
        assert!(!history.can_go_back(&"home", valid));
        assert_eq!(history.back(&"home", valid), None);
    }

    #[test]
    fn the_current_page_is_never_a_step() {
        let mut history = History::default();
        history.visit("home");
        assert!(!history.can_go_back(&"home", always));
        assert_eq!(history.back(&"home", always), None);
    }

    #[test]
    fn only_the_newest_visits_are_kept() {
        let mut history = History::default();
        for index in 0..LIMIT + 10 {
            history.visit(index);
        }
        let mut steps = 0;
        let mut current = LIMIT + 10;
        while let Some(page) = history.back(&current, |_| true) {
            current = page;
            steps += 1;
        }
        assert_eq!(steps, LIMIT);
        assert_eq!(current, 10);
    }
}
