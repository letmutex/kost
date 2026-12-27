/// Yield the one-based line number, byte offset and content without CR/LF.
/// Keep byte offsets in the original source, including for invalid UTF-8.
pub(super) fn source_lines(source: &[u8]) -> impl Iterator<Item = (u32, usize, &[u8])> {
    let mut start = 0;
    memchr::memchr_iter(b'\n', source)
        .chain(std::iter::once(source.len()))
        .enumerate()
        .map_while(move |(index, end)| {
            if start >= source.len() {
                return None;
            }
            let offset = start;
            let line = &source[offset..end];
            start = end + 1;
            Some((
                index as u32 + 1,
                offset,
                line.strip_suffix(b"\r").unwrap_or(line),
            ))
        })
}

/// AST exclusion ranges are ordered and disjoint. The rules visit offsets in order.
pub(super) fn exclusion_check(mut ranges: &[(usize, usize)]) -> impl FnMut(usize) -> bool + '_ {
    move |offset| {
        while let Some(&(start, end)) = ranges.first() {
            if offset < start {
                return false;
            }
            if offset < end {
                return true;
            }
            ranges = &ranges[1..];
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::source_lines;

    #[test]
    fn line_offsets_include_crlf_and_preserve_unterminated_bytes() {
        assert_eq!(
            source_lines(b"a\r\n\n\xff").collect::<Vec<_>>(),
            [(1, 0, &b"a"[..]), (2, 3, b""), (3, 4, b"\xff")]
        );
        assert_eq!(source_lines(b"\n").count(), 1);
        assert_eq!(source_lines(b"").count(), 0);
    }
}
