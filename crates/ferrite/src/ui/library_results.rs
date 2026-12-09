//! Catalogue browsing. The local index is addressable in full. ZXInfo result
//! slots are filled a page at a time as they become visible.
use super::{Config, LibraryWindow, Query, local::LocalState};
use crate::library::{BrowseHits, SearchPage, Summary};
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;

enum Rows {
    Local { matches: zx_library::zxdb::CatalogueMatches, visible: HashMap<usize, Summary> },
    Remote { total: u64, size: usize, pages: BTreeMap<u32, Vec<Summary>> },
}

pub(super) struct BrowseResults {
    query: Query,
    rows: Rows,
    mine: Option<Vec<usize>>,
    folder_generation: Option<u64>,
    artwork: Option<(Range<usize>, bool, bool)>,
    pub(super) pending: Option<u32>,
    pub(super) failed: Option<u32>,
}

impl BrowseResults {
    pub(super) fn new(query: Query, hits: BrowseHits) -> Self {
        let rows = match hits {
            BrowseHits::Catalogue(matches) => Rows::Local { matches, visible: HashMap::new() },
            BrowseHits::Page(p) => Rows::Remote {
                total: p.total,
                size: p.page_size.max(1) as usize,
                pages: BTreeMap::from([(p.page, p.hits)]),
            },
        };
        Self { query, rows, mine: None, folder_generation: None, artwork: None, pending: None, failed: None }
    }

    fn total(&self) -> usize {
        match &self.rows {
            Rows::Local { matches, .. } => matches.len(),
            Rows::Remote { total, .. } => usize::try_from(*total).unwrap_or(usize::MAX),
        }
    }

    fn count(&self) -> usize {
        if let Some(mine) = &self.mine {
            return mine.len();
        }
        match &self.rows {
            Rows::Local { matches, .. } => matches.len(),
            Rows::Remote { total, .. } => (*total).min(zx_library::MAX_RESULTS) as usize,
        }
    }

    fn raw_index(&self, i: usize) -> Option<usize> {
        self.mine.as_ref().map_or_else(|| (i < self.count()).then_some(i), |mine| mine.get(i).copied())
    }

    fn raw_hit(&self, i: usize) -> Option<&Summary> {
        match &self.rows {
            Rows::Local { visible, .. } => visible.get(&i),
            Rows::Remote { size, pages, .. } => pages.get(&((i / size) as u32))?.get(i % size),
        }
    }

    fn id(&self, i: usize) -> Option<String> {
        let i = self.raw_index(i)?;
        match &self.rows {
            Rows::Local { matches, .. } => matches.id(i),
            Rows::Remote { .. } => self.raw_hit(i).map(|h| h.id.clone()),
        }
    }

    fn position(&self, id: &str) -> Option<usize> {
        let raw = match &self.rows {
            Rows::Local { matches, .. } => matches.position(id)?,
            Rows::Remote { pages, size, .. } => pages
                .iter()
                .find_map(|(&p, hits)| hits.iter().position(|h| h.id == id).map(|n| p as usize * size + n))?,
        };
        self.mine.as_ref().map_or(Some(raw), |mine| mine.binary_search(&raw).ok())
    }

    pub(super) fn first_playable(&self) -> Option<String> {
        match &self.rows {
            Rows::Local { matches, .. } => {
                (0..matches.len()).filter_map(|i| matches.summary(i)).find(Summary::is_distributable).map(|h| h.id)
            }
            Rows::Remote { pages, .. } => pages.values().flatten().find(|h| h.is_distributable()).map(|h| h.id.clone()),
        }
    }

    fn update_filter(&mut self, folders: &LocalState) {
        if !folders.only_mine {
            if self.mine.take().is_some() {
                self.artwork = None;
            }
            self.folder_generation = None;
            return;
        }
        if self.folder_generation == Some(folders.generation()) {
            return;
        }
        self.folder_generation = Some(folders.generation());
        let mine = match &self.rows {
            Rows::Local { matches, .. } => {
                (0..matches.len()).filter(|&i| matches.title(i).is_some_and(|name| folders.has_title(name))).collect()
            }
            Rows::Remote { pages, size, .. } => pages
                .iter()
                .flat_map(|(&p, hits)| {
                    hits.iter()
                        .enumerate()
                        .filter(|(_, h)| folders.has_title(&h.title))
                        .map(move |(i, _)| p as usize * size + i)
                })
                .collect(),
        };
        self.mine = Some(mine);
        self.artwork = None;
    }

    fn expand_visible(&mut self, range: Range<usize>) {
        if let Rows::Local { matches, visible } = &mut self.rows {
            let raw = |i| self.mine.as_ref().map_or(i, |mine| mine[i]);
            let needed: std::collections::HashSet<_> = range.map(raw).collect();
            visible.retain(|i, _| needed.contains(i));
            for i in needed {
                if let std::collections::hash_map::Entry::Vacant(entry) = visible.entry(i)
                    && let Some(hit) = matches.summary(i)
                {
                    entry.insert(hit);
                }
            }
        }
    }

    fn missing_page(&self, visible: &Range<usize>, has_folders: bool) -> Option<u32> {
        let Rows::Remote { pages, size, total } = &self.rows else { return None };
        let count = (*total).min(zx_library::MAX_RESULTS) as usize;
        if count == 0 {
            return None;
        }
        let last = (count - 1) / size;
        let range = if let Some(mine) = &self.mine {
            if !has_folders || visible.end < mine.len() {
                return None;
            }
            0..=last
        } else {
            if visible.is_empty() {
                return None;
            }
            visible.start / size..=((visible.end - 1) / size).min(last)
        };
        range.map(|p| p as u32).find(|p| !pages.contains_key(p))
    }

    pub(super) fn receive(&mut self, p: SearchPage) {
        let Rows::Remote { pages, total, .. } = &mut self.rows else { return };
        *total = p.total;
        pages.insert(p.page, p.hits);
        self.pending = None;
        self.folder_generation = None;
        self.artwork = None;
    }
}

impl LibraryWindow {
    pub(super) fn update_online_filter(&mut self) {
        if let Some(p) = &mut self.page {
            p.update_filter(&self.local);
        }
    }

    pub(super) fn online_count(&self) -> usize {
        self.page.as_ref().map_or(0, BrowseResults::count)
    }
    pub(super) fn online_total(&self) -> usize {
        self.page.as_ref().map_or(0, BrowseResults::total)
    }
    pub(super) fn online_id(&self, i: usize) -> Option<String> {
        self.page.as_ref()?.id(i)
    }
    pub(super) fn online_position(&self, id: &str) -> Option<usize> {
        self.page.as_ref()?.position(id)
    }
    pub(super) fn online_hit(&self, i: usize) -> Option<&Summary> {
        let p = self.page.as_ref()?;
        p.raw_hit(p.raw_index(i)?)
    }

    pub(super) fn clear_online_artwork_queue(&mut self) {
        if let Some(p) = &mut self.page {
            p.artwork = None;
        }
        if let Some(svc) = &self.svc {
            svc.clear_thumbnails();
        }
    }

    pub(super) fn prepare_online_range(&mut self, cfg: &Config, range: Range<usize>) {
        let Some(p) = &mut self.page else { return };
        let count = p.count();
        let visible = range.start.min(count)..range.end.min(count);
        if p.pending.is_none()
            && p.failed.is_none()
            && let Some(index) = p.missing_page(&visible, self.local.titles_len() > 0)
            && let Some(svc) = &self.svc
        {
            p.pending = Some(index);
            svc.more(self.seq, Query { page: index, ..p.query.clone() });
            // The spinner is only for the initial search or an empty filtered list.
            self.searching = count == 0;
        }
        let key = (visible.clone(), cfg.library.thumbnails, cfg.library.offline);
        if p.artwork.as_ref() == Some(&key) {
            return;
        }
        p.artwork = Some(key);
        p.expand_visible(visible.clone());
        // Keep previously decoded textures warm while bounding the catalogue's
        // graphics memory. Folder-generated previews have a separate cache.
        if self.thumbs.len() > 256 {
            let visible_ids: std::collections::HashSet<_> = visible.clone().filter_map(|i| p.id(i)).collect();
            self.thumbs.retain(|id, _| id.starts_with("local:") || visible_ids.contains(id));
        }
        let hits = if cfg.library.thumbnails {
            visible
                .filter_map(|i| p.raw_hit(p.raw_index(i)?))
                .filter(|h| !self.thumbs.contains_key(&h.id))
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        if let Some(svc) = &self.svc {
            svc.visible_thumbnails(hits);
        }
    }

    pub(super) fn retry_online(&mut self, cfg: &Config) {
        if let Some(p) = &mut self.page
            && let Some(index) = p.failed.take()
            && let Some(svc) = &self.svc
        {
            self.search_error = None;
            p.pending = Some(index);
            svc.more(self.seq, Query { page: index, ..p.query.clone() });
        } else {
            self.search(cfg, 0, self.random);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(index: u32, total: u64) -> SearchPage {
        let json = include_str!("../../../zx-library/tests/fixtures/search_horace.json");
        let mut page = SearchPage::from_json(json, index, 20).unwrap();
        page.total = total;
        page
    }

    #[test]
    fn remote_scroll_requests_the_visible_page_and_keeps_previous_pages() {
        let mut results = BrowseResults::new(Query::default(), BrowseHits::Page(page(0, 15_000)));
        assert_eq!(results.count(), 10_000);
        let near_end = 9_990..10_000;
        let first = results.id(0);
        assert!(first.is_some());
        assert_eq!(results.missing_page(&near_end, false), Some(499));
        assert!(results.id(9_980).is_none());
        let mut last_page = page(499, 15_000);
        last_page.hits[0].id = "end".into();
        results.receive(last_page);
        assert_eq!(results.id(9_980).as_deref(), Some("end"));
        assert_eq!(results.position("end"), Some(9_980));
        assert_eq!(results.missing_page(&near_end, false), None);
        assert_eq!(results.id(0), first);
        results.mine = Some(vec![2, 9_980]);
        assert_eq!(results.id(1).as_deref(), Some("end"));
        assert_eq!(results.position("end"), Some(1));
        assert_eq!(results.missing_page(&(0..2), true), Some(1));
        assert_eq!(results.missing_page(&(0..2), false), None);
    }
}
