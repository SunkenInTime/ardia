use std::rc::Rc;

use super::{Row, SETTLE_SLOP};
use crate::scale;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Header(usize),
    Row(usize),
}

impl Place {
    pub fn key(self) -> String {
        match self {
            Place::Header(at) => format!("header:{at}"),
            Place::Row(at) => format!("row:{at}"),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sections {
    pub first_rows: Rc<[usize]>,
    pub rows: usize,
    pub header_height: f32,
    pub row_height: f32,
}

pub(super) fn first_not(count: usize, before: impl Fn(usize) -> bool) -> usize {
    let (mut low, mut high) = (0, count);
    while low < high {
        let middle = low + (high - low) / 2;
        if before(middle) {
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    low
}

impl Sections {
    pub fn drawn_on(mut self, display: f32) -> Sections {
        let interface = scale::current();
        for height in [&mut self.header_height, &mut self.row_height] {
            let drawn = scale::snap_to_device(*height * interface, display) / interface;
            if (drawn - *height).abs() > SETTLE_SLOP {
                *height = drawn;
            }
        }
        self
    }

    pub fn count(&self) -> usize {
        self.first_rows.len() + self.rows
    }

    fn headers_through(&self, index: usize) -> usize {
        let first_rows = &self.first_rows;
        first_not(first_rows.len(), |at| first_rows[at] + at <= index)
    }

    pub fn place(&self, index: usize) -> Option<Place> {
        if index >= self.count() {
            return None;
        }
        let headers = self.headers_through(index);
        Some(match headers.checked_sub(1) {
            Some(last) if self.first_rows[last] + last == index => Place::Header(last),
            _ => Place::Row(index - headers),
        })
    }

    pub fn find(&self, key: &str) -> Option<usize> {
        let (kind, at) = key.split_once(':')?;
        let at: usize = at.parse().ok()?;
        match kind {
            "header" => Some(self.first_rows.get(at)? + at),
            "row" if at < self.rows => {
                Some(at + self.first_rows.partition_point(|&first| first <= at))
            }
            _ => None,
        }
    }

    pub fn row(&self, index: usize) -> Row {
        let (headers, height) = match self.place(index) {
            Some(Place::Header(at)) => (at, self.header_height),
            Some(Place::Row(at)) => (index - at, self.row_height),
            None => (self.first_rows.len(), self.row_height),
        };
        Row {
            top: self.stacked(headers, index - headers),
            height,
        }
    }

    pub fn total(&self) -> f32 {
        self.stacked(self.first_rows.len(), self.rows)
    }

    fn stacked(&self, headers: usize, rows: usize) -> f32 {
        headers as f32 * self.header_height + rows as f32 * self.row_height
    }
}
