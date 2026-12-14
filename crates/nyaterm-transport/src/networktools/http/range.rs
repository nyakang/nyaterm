//! `Range: bytes=...` parsing and clamping.
//!
//! Only a single byte range is supported. A malformed or unsatisfiable range is
//! reported so the session can answer 416 with `Content-Range: bytes */len`
//! instead of silently sending the whole representation.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RangeSpec {
    /// `bytes=start-end`
    FromTo(u64, u64),
    /// `bytes=start-`
    From(u64),
    /// `bytes=-suffix`
    Suffix(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RangeError {
    /// The header is not a single `bytes` range.
    Malformed,
    /// The range lies outside the selected representation.
    Unsatisfiable,
}

pub(crate) fn parse(value: &str) -> Result<RangeSpec, RangeError> {
    let value = value.trim();
    let Some(prefix) = value.get(..6) else {
        return Err(RangeError::Malformed);
    };
    if !prefix.eq_ignore_ascii_case("bytes=") {
        return Err(RangeError::Malformed);
    }
    let list = value[6..].trim();
    // Multipart ranges would need a different response body; refuse rather than
    // returning only the first part of what the client asked for.
    if list.contains(',') {
        return Err(RangeError::Malformed);
    }
    let (start, end) = list.split_once('-').ok_or(RangeError::Malformed)?;
    let start = start.trim();
    let end = end.trim();
    if start.is_empty() && end.is_empty() {
        return Err(RangeError::Malformed);
    }
    if start.is_empty() {
        let suffix = end.parse::<u64>().map_err(|_| RangeError::Malformed)?;
        return Ok(RangeSpec::Suffix(suffix));
    }
    let start = start.parse::<u64>().map_err(|_| RangeError::Malformed)?;
    if end.is_empty() {
        return Ok(RangeSpec::From(start));
    }
    let end = end.parse::<u64>().map_err(|_| RangeError::Malformed)?;
    Ok(RangeSpec::FromTo(start, end))
}

/// Resolve a range against a representation length, inclusive of both ends.
pub(crate) fn resolve(spec: RangeSpec, len: u64) -> Result<(u64, u64), RangeError> {
    if len == 0 {
        return Err(RangeError::Unsatisfiable);
    }
    match spec {
        RangeSpec::FromTo(start, end) => {
            if start > end || start >= len {
                return Err(RangeError::Unsatisfiable);
            }
            Ok((start, end.min(len - 1)))
        }
        RangeSpec::From(start) => {
            if start >= len {
                return Err(RangeError::Unsatisfiable);
            }
            Ok((start, len - 1))
        }
        RangeSpec::Suffix(suffix) => {
            if suffix == 0 {
                return Err(RangeError::Unsatisfiable);
            }
            let start = len.saturating_sub(suffix);
            Ok((start, len - 1))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{RangeError, RangeSpec, parse, resolve};

    #[test]
    fn every_single_range_shape_is_parsed() {
        assert_eq!(parse("bytes=0-9"), Ok(RangeSpec::FromTo(0, 9)));
        assert_eq!(parse("bytes=5-"), Ok(RangeSpec::From(5)));
        assert_eq!(parse("bytes=-5"), Ok(RangeSpec::Suffix(5)));
        assert_eq!(parse(" Bytes=0-0 "), Ok(RangeSpec::FromTo(0, 0)));
    }

    #[test]
    fn malformed_and_multipart_ranges_are_refused() {
        for value in [
            "items=0-1",
            "bytes=0",
            "bytes=-",
            "bytes=a-b",
            "bytes=0-1,3-4",
        ] {
            assert_eq!(parse(value), Err(RangeError::Malformed), "{value}");
        }
    }

    #[test]
    fn ranges_are_clamped_to_the_representation() {
        assert_eq!(resolve(RangeSpec::FromTo(0, 9), 10), Ok((0, 9)));
        assert_eq!(resolve(RangeSpec::FromTo(0, 99), 10), Ok((0, 9)));
        assert_eq!(resolve(RangeSpec::From(5), 10), Ok((5, 9)));
        assert_eq!(resolve(RangeSpec::Suffix(4), 10), Ok((6, 9)));
        assert_eq!(resolve(RangeSpec::Suffix(99), 10), Ok((0, 9)));
    }

    #[test]
    fn unsatisfiable_ranges_are_reported() {
        assert_eq!(
            resolve(RangeSpec::FromTo(5, 2), 10),
            Err(RangeError::Unsatisfiable)
        );
        assert_eq!(
            resolve(RangeSpec::FromTo(10, 20), 10),
            Err(RangeError::Unsatisfiable)
        );
        assert_eq!(
            resolve(RangeSpec::From(10), 10),
            Err(RangeError::Unsatisfiable)
        );
        assert_eq!(
            resolve(RangeSpec::Suffix(0), 10),
            Err(RangeError::Unsatisfiable)
        );
        assert_eq!(
            resolve(RangeSpec::FromTo(0, 0), 0),
            Err(RangeError::Unsatisfiable)
        );
    }
}
