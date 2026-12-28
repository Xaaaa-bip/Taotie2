use ws_core::Result;

use super::err;

fn read_u16_be(b: &[u8], off: usize) -> Option<u16> {
    let s = b.get(off..off + 2)?;
    Some(u16::from_be_bytes([s[0], s[1]]))
}

/// Patch Constant Pool `CONSTANT_Utf8` entries of a Java class in place.
/// Returns the number of replacements performed.
pub fn patch_java_class_utf8(class: &mut [u8], replacements: &[(&str, &str)]) -> Result<usize> {
    if class.len() < 10 || class[0..4] != [0xCA, 0xFE, 0xBA, 0xBE] {
        return Err(err("not a java class (bad magic)"));
    }
    let cp_count =
        read_u16_be(class, 8).ok_or_else(|| err("truncated java class header"))? as usize;
    let mut pos = 10usize;
    let mut replaced = 0usize;
    let mut i = 1usize;
    while i < cp_count {
        let tag = *class
            .get(pos)
            .ok_or_else(|| err("truncated java constant pool tag"))?;
        pos += 1;
        match tag {
            1 => {
                let len =
                    read_u16_be(class, pos).ok_or_else(|| err("truncated utf8 length"))? as usize;
                pos += 2;
                let end = pos
                    .checked_add(len)
                    .ok_or_else(|| err("constant pool length overflow"))?;
                if end > class.len() {
                    return Err(err("truncated java constant pool utf8 entry"));
                }
                if let Ok(text) = std::str::from_utf8(&class[pos..end]) {
                    for (placeholder, replacement) in replacements {
                        if placeholder.is_empty() || !text.contains(placeholder) {
                            continue;
                        }
                        let new_text = text.replace(placeholder, replacement);
                        let nb = new_text.as_bytes();
                        if nb.len() > len {
                            return Err(err(format!(
                                "java template replacement is too long: {placeholder} -> {replacement}"
                            )));
                        }
                        class[pos..pos + nb.len()].copy_from_slice(nb);
                        if nb.len() < len {
                            class[pos + nb.len()..end].fill(b' ');
                        }
                        replaced += 1;
                        break;
                    }
                }
                pos = end;
            }
            3 | 4 => pos += 4,
            5 | 6 => {
                pos += 8;
                i += 1; // long/double occupy two constant pool slots
            }
            7 | 8 | 16 | 19 | 20 => pos += 2,
            9 | 10 | 11 | 12 | 17 | 18 => pos += 4,
            15 => pos += 3,
            other => {
                return Err(err(format!(
                    "unsupported java constant pool tag: {other} at index {i}"
                )))
            }
        }
        if pos > class.len() {
            return Err(err("truncated java constant pool"));
        }
        i += 1;
    }
    Ok(replaced)
}

/// Patch Constant Pool `CONSTANT_Utf8` entries of a Java class, allowing
/// replacements to grow or shrink (rebuilds the constant pool and appends the
/// remainder of the class file unchanged; class files contain no absolute
/// offsets into the constant pool).
/// Returns `(new_class_bytes, replacement_count)`.
pub fn patch_java_class_utf8_resize(
    class: &[u8],
    replacements: &[(&str, &str)],
) -> Result<(Vec<u8>, usize)> {
    if class.len() < 10 || class[0..4] != [0xCA, 0xFE, 0xBA, 0xBE] {
        return Err(err("not a java class (bad magic)"));
    }
    let cp_count =
        read_u16_be(class, 8).ok_or_else(|| err("truncated java class header"))? as usize;
    let mut out = Vec::with_capacity(class.len() + 1024);
    out.extend_from_slice(&class[..10]);
    let mut pos = 10usize;
    let mut replaced = 0usize;
    let mut i = 1usize;
    while i < cp_count {
        let entry_start = pos;
        let tag = *class
            .get(pos)
            .ok_or_else(|| err("truncated java constant pool tag"))?;
        pos += 1;
        let mut custom_written = false;
        match tag {
            1 => {
                let len =
                    read_u16_be(class, pos).ok_or_else(|| err("truncated utf8 length"))? as usize;
                pos += 2;
                let end = pos
                    .checked_add(len)
                    .ok_or_else(|| err("constant pool length overflow"))?;
                if end > class.len() {
                    return Err(err("truncated java constant pool utf8 entry"));
                }
                if let Ok(text) = std::str::from_utf8(&class[pos..end]) {
                    let mut new_text = text.to_string();
                    for (placeholder, replacement) in replacements {
                        if placeholder.is_empty() || !new_text.contains(placeholder) {
                            continue;
                        }
                        new_text = new_text.replace(placeholder, replacement);
                        replaced += 1;
                    }
                    if new_text != text {
                        let nb = new_text.as_bytes();
                        if nb.len() > u16::MAX as usize {
                            return Err(err("java constant pool utf8 entry too long"));
                        }
                        out.push(1u8);
                        out.extend_from_slice(&(nb.len() as u16).to_be_bytes());
                        out.extend_from_slice(nb);
                        custom_written = true;
                    }
                }
                pos = end;
            }
            3 | 4 => pos += 4,
            5 | 6 => {
                pos += 8;
                i += 1; // long/double occupy two constant pool slots
            }
            7 | 8 | 16 | 19 | 20 => pos += 2,
            9 | 10 | 11 | 12 | 17 | 18 => pos += 4,
            15 => pos += 3,
            other => {
                return Err(err(format!(
                    "unsupported java constant pool tag: {other} at index {i}"
                )))
            }
        }
        if pos > class.len() {
            return Err(err("truncated java constant pool"));
        }
        if !custom_written {
            out.extend_from_slice(&class[entry_start..pos]);
        }
        i += 1;
    }
    out.extend_from_slice(&class[pos..]);
    Ok((out, replaced))
}
