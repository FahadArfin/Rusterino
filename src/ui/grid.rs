use crate::{
    catalog::{Catalog, Provider},
    library::Library,
};

const HEADER: i32 = 32;
const CELL: i32 = 60;

#[derive(Default)]
pub(super) struct Grid {
    pub rows: Vec<Row>,
    pub height: i32,
}

pub(super) enum Row {
    Heading { y: i32, text: String },
    Cells { y: i32, items: Vec<usize> },
}

impl Row {
    fn top(&self) -> i32 {
        match self {
            Self::Heading { y, .. } | Self::Cells { y, .. } => *y,
        }
    }
}

impl Grid {
    // Store only catalog indices. Scrolling and hit testing never load images.
    pub(super) fn rebuild(
        &mut self,
        catalog: &Catalog,
        library: &Library,
        query: &str,
        provider: Option<Provider>,
        channel: &str,
        cols: usize,
    ) {
        self.rows.clear();
        self.height = 0;
        if cols == 0 {
            return;
        }
        let matches = catalog.matches(query, provider);
        if !query.trim().is_empty() {
            self.cells(&matches, cols);
            return;
        }

        let available = |i: &usize| provider.is_none_or(|p| p == catalog.items[*i].provider);
        let mut favorites = library.favorites(&catalog.items);
        favorites.retain(available);
        self.section("Favorites", &favorites, cols);
        let mut recent = library.recent_for(&catalog.items, provider);
        recent.truncate(cols);
        self.section("Recently used", &recent, cols);

        // With an empty query the catalog ranks all channel entries first.
        let split = matches.partition_point(|&i| catalog.items[i].channel);
        let (local, global) = matches.split_at(split);
        self.section(&format!("{channel} • Channel emotes"), local, cols);
        self.section("Global emotes", global, cols);
    }

    fn section(&mut self, name: &str, items: &[usize], cols: usize) {
        if !items.is_empty() {
            self.rows.push(Row::Heading {
                y: self.height,
                text: name.into(),
            });
            self.height += HEADER;
            self.cells(items, cols);
        }
    }

    fn cells(&mut self, items: &[usize], cols: usize) {
        for chunk in items.chunks(cols) {
            self.rows.push(Row::Cells {
                y: self.height,
                items: chunk.to_vec(),
            });
            self.height += CELL;
        }
    }

    /// Input y is measured from the top of the full content, including scroll.
    pub fn hit(&self, col: usize, y: i32) -> Option<usize> {
        if !(0..self.height).contains(&y) {
            return None;
        }
        let next = self.rows.partition_point(|row| row.top() <= y);
        match &self.rows[next - 1] {
            Row::Heading { .. } => None,
            Row::Cells { items, .. } => items.get(col).copied(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::Entry;

    fn catalog() -> Catalog {
        let mut catalog = Catalog::default();
        catalog.extend(
            [
                ("Pog", Provider::Twitch, false),
                ("WidePog", Provider::Seven, true),
                ("PogCat", Provider::Seven, true),
                ("Clap", Provider::Seven, true),
            ]
            .into_iter()
            .map(|(name, provider, channel)| Entry {
                name: name.into(),
                url: format!("https://example.invalid/{name}"),
                provider,
                channel,
            })
            .collect(),
        );
        catalog
    }

    #[test]
    fn heading_boundaries_and_partial_row() {
        let mut grid = Grid::default();
        grid.rebuild(&catalog(), &Library::default(), "", None, "abc", 2);
        assert_eq!(grid.height, 244);
        assert!(matches!(&grid.rows[0], Row::Heading {text, ..} if text == "abc • Channel emotes"));
        for y in [-1, 0, 31, 152, 183, 244] {
            assert_eq!(grid.hit(0, y), None);
        }
        assert_eq!(grid.hit(0, 32), Some(3));
        assert_eq!(grid.hit(1, 91), Some(2));
        assert_eq!(grid.hit(0, 92), Some(1));
        assert_eq!(grid.hit(1, 151), None);
        assert_eq!(grid.hit(0, 184), Some(0));
        assert_eq!(grid.hit(0, 243), Some(0));
    }

    #[test]
    fn filter_sections_and_rank_search_without_duplicates() {
        let mut grid = Grid::default();
        let catalog = catalog();
        let mut lib = Library::default();
        for entry in &catalog.items {
            lib.used(entry);
        }
        lib.toggle(&catalog.items[0]);
        lib.toggle(&catalog.items[2]);
        grid.rebuild(&catalog, &lib, "  ", Some(Provider::Seven), "abc", 2);
        assert_eq!(grid.height, 3 * HEADER + 4 * CELL);
        assert_eq!(grid.hit(0, 32), Some(2));
        assert_eq!(grid.hit(1, 32), None);
        assert_eq!(grid.hit(0, 124), Some(3));
        assert_eq!(grid.hit(1, 124), Some(2));
        grid.rebuild(&catalog, &lib, "pog", None, "abc", 3);
        assert_eq!(grid.height, CELL);
        assert_eq!(grid.hit(0, 0), Some(2));
        assert_eq!(grid.hit(1, 0), Some(0));
        assert_eq!(grid.hit(2, 0), Some(1));
        grid.rebuild(&catalog, &lib, "pog", Some(Provider::Ffz), "abc", 3);
        assert_eq!(grid.height, 0);
        assert_eq!(grid.hit(0, 0), None);
        grid.rebuild(&catalog, &lib, "", None, "abc", 0);
        assert!(grid.rows.is_empty());
    }
}
