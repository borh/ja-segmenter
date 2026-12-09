#[cfg(all(
    target_os = "macos",
    target_arch = "aarch64",
    target_endian = "little",
    target_feature = "neon"
))]
#[path = "utf8.rs"]
mod utf8;
#[cfg(not(all(
    target_os = "macos",
    target_arch = "aarch64",
    target_endian = "little",
    target_feature = "neon"
)))]
use simdutf8::basic as utf8;

pub(crate) fn starts_reporting_line(line: &str) -> bool {
    reporting_onset(line.trim_start_matches(|c: char| c != '\n' && c.is_whitespace()))
}

fn first_invalid(bytes: &[u8]) -> usize {
    bytes.utf8_chunks().next().unwrap().valid().len()
}

fn checked<'a, E>(
    bytes: &'a [u8],
    offset: u64,
    invalid: &mut impl FnMut(u64) -> Result<(), E>,
) -> Result<Option<&'a str>, E> {
    match utf8::from_utf8(bytes) {
        Ok(text) => Ok(Some(text)),
        Err(_) => {
            let first = first_invalid(bytes);
            invalid(offset + first as u64)?;
            Ok(None)
        }
    }
}

pub(crate) fn decode<'a, E>(
    bytes: &'a [u8],
    offset: u64,
    invalid: &mut impl FnMut(u64) -> Result<(), E>,
) -> Result<std::borrow::Cow<'a, str>, E> {
    Ok(match checked(bytes, offset, invalid)? {
        Some(text) => std::borrow::Cow::Borrowed(text),
        None => String::from_utf8_lossy(bytes),
    })
}

pub(crate) fn read_chunks<E>(
    mut input: impl std::io::BufRead,
    target_bytes: std::num::NonZeroUsize,
    join_attribution: bool,
    read_error: impl Fn(std::io::Error) -> E,
    mut invalid: impl FnMut(u64) -> Result<(), E>,
    mut consume: impl FnMut(&[u8], &str, u64) -> Result<(), E>,
) -> Result<(), E> {
    use std::io::Read;
    let mut offset = 0;
    let mut batch = Vec::new();
    let mut next_line = Vec::new();
    'batches: loop {
        if batch.len() < target_bytes.get() || batch == b"\n" {
            let wanted = target_bytes.get().saturating_sub(batch.len()).max(1);
            if input
                .by_ref()
                .take(wanted as u64)
                .read_to_end(&mut batch)
                .map_err(&read_error)?
                < wanted
            {
                break;
            }
        }
        if !batch.ends_with(b"\n") {
            input.read_until(b'\n', &mut batch).map_err(&read_error)?;
        }
        if join_attribution && let Some(prefix) = batch.strip_suffix(b"\n") {
            let start = memchr::memrchr(b'\n', prefix).map_or(0, |i| i + 1);
            let tail = String::from_utf8_lossy(&prefix[start..]);
            let mut may_join = ends_in_short_quote(tail.trim_end());
            if may_join {
                // The next read may block. The tail has already been decoded; inspect
                // earlier lines first so diagnostics use the first invalid source byte.
                if start > 1 {
                    checked(&prefix[..start], offset, &mut invalid)?;
                }
                if matches!(tail, std::borrow::Cow::Owned(_)) {
                    let first = first_invalid(&prefix[start..]);
                    invalid(offset + (start + first) as u64)?;
                }
            }
            while may_join {
                if input
                    .read_until(b'\n', &mut next_line)
                    .map_err(&read_error)?
                    == 0
                {
                    break 'batches;
                }
                let line = String::from_utf8_lossy(&next_line);
                if matches!(line, std::borrow::Cow::Owned(_)) {
                    let first = first_invalid(&next_line);
                    invalid(offset + batch.len() as u64 + first as u64)?;
                }
                if !starts_reporting_line(&line) {
                    break;
                }
                may_join = line.ends_with('\n') && ends_in_short_quote(line.trim_end());
                batch.extend_from_slice(&next_line);
                next_line.clear();
            }
        }
        let Some(prefix) = batch.strip_suffix(b"\n") else {
            break;
        };
        if !prefix.is_empty() {
            consume(prefix, &decode(prefix, offset, &mut invalid)?, offset)?;
            offset += prefix.len() as u64;
        }
        batch.clear();
        batch.push(b'\n');
        batch.extend_from_slice(&next_line);
        next_line.clear();
    }
    if !batch.is_empty() {
        consume(&batch, &decode(&batch, offset, &mut invalid)?, offset)?;
    }
    Ok(())
}

pub(crate) fn ends_in_short_quote(text: &str) -> bool {
    let mut chars = text.chars().rev();
    let opener = match chars.next() {
        Some('」') => '「',
        Some('』') => '『',
        _ => return false,
    };
    for (length, ch) in chars.take(141).enumerate() {
        if ch == opener {
            return length > 0;
        }
        if matches!(ch, '「' | '」' | '『' | '』' | '\n') {
            return false;
        }
    }
    false
}

pub(crate) fn reporting_onset(text: &str) -> bool {
    const EXCEPTIONS: [&str; 7] = [
        "ところが",
        "とても",
        "とつぜん",
        "とにかく",
        "とりあえず",
        "とくに",
        "ときどき",
    ];
    (text.starts_with('と') || text.starts_with("って"))
        && !EXCEPTIONS.iter().any(|prefix| text.starts_with(prefix))
}
