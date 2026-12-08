//! Album rating derived from track ratings.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AlbumRating {
    /// Mean of the rated tracks (rating > 0), `None` if no track is rated.
    pub average: Option<f64>,
    /// `average` rounded to the nearest half star (0 if unrated), for the star display.
    pub stars: f64,
    pub rated: usize,
    pub total: usize,
}

/// Only rated tracks count; unrated (0) tracks neither lower nor raise the average.
pub fn album_rating(ratings: impl IntoIterator<Item = u8>) -> AlbumRating {
    let (mut sum, mut rated, mut total) = (0u32, 0usize, 0usize);
    for r in ratings {
        total += 1;
        if r > 0 {
            sum += r.min(5) as u32;
            rated += 1;
        }
    }
    let average = (rated > 0).then(|| sum as f64 / rated as f64);
    let stars = average.map(|a| (a * 2.0).round() / 2.0).unwrap_or(0.0);
    AlbumRating { average, stars, rated, total }
}

/// Clicking the star that is already set clears the rating.
pub fn next_rating(current: u8, clicked: u8) -> u8 {
    if current == clicked { 0 } else { clicked.min(5) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unrated_tracks_are_ignored() {
        let r = album_rating([4, 5, 0, 3, 0, 0, 4, 0, 5, 4]);
        assert_eq!((r.rated, r.total), (6, 10));
        assert!((r.average.unwrap() - 25.0 / 6.0).abs() < 1e-9);
        assert_eq!(r.stars, 4.0);
    }

    #[test]
    fn rounds_to_half_stars() {
        assert_eq!(album_rating([4, 5]).stars, 4.5);
        assert_eq!(album_rating([4, 4, 5]).stars, 4.5); // 4.33 -> 4.5
        assert_eq!(album_rating([4, 4, 4, 5]).stars, 4.5); // 4.25: exactly between, rounds up
        assert_eq!(album_rating([4, 4, 4, 4, 5]).stars, 4.0); // 4.2
    }

    #[test]
    fn no_ratings() {
        let r = album_rating([0, 0, 0]);
        assert_eq!((r.average, r.stars, r.rated, r.total), (None, 0.0, 0, 3));
        assert_eq!(album_rating([]).total, 0);
    }

    #[test]
    fn clicking_set_star_clears() {
        assert_eq!(next_rating(3, 3), 0);
        assert_eq!(next_rating(3, 5), 5);
        assert_eq!(next_rating(0, 1), 1);
        assert_eq!(next_rating(0, 9), 5);
    }
}
