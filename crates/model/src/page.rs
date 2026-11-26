use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub offset: u32,
    pub limit: u32,
    pub total: u32,
}

impl<T> Page<T> {
    pub fn empty() -> Self {
        Self {
            items: Vec::new(),
            offset: 0,
            limit: 0,
            total: 0,
        }
    }

    pub fn has_more(&self) -> bool {
        self.offset as usize + self.items.len() < self.total as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_has_more() {
        let page = Page {
            items: vec![1, 2],
            offset: 0,
            limit: 2,
            total: 3,
        };
        assert!(page.has_more());

        let page = Page {
            items: vec![1, 2],
            offset: 0,
            limit: 2,
            total: 2,
        };
        assert!(!page.has_more());
    }
}
