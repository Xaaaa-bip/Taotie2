//! PE → position-independent shellcode converter (Glutton `pe_to_shellcode.rs` equivalent).
//!
//! The output layout is:
//!   `MZER` + `E8 00000000` (call +0) + `5B` (pop rbx; rbx = image base) + `48 83 EB 09`
//!   + `53` (push rbx) + `48 81 C3 <imageSize:u32>` + `FF D3 C3` (call stub; ret)
//!   + mapped image (`SizeOfImage`, section headers normalized to virtual layout)
//!   + optional appended payload
//!   + stub64/stub32.bin (self-contained reflective loader that maps the image and calls
//!     its entry point).
//!
//! Mirrors `pe_to_shellcode_buf` in `assets/runtime/java/native/wsnext_native.c`.

/// Embedded reflective loader stubs (also uploaded to targets as `s64.dat` / `s32.dat`).
pub const STUB64: &[u8] = include_bytes!("../../../assets/runtime/java/modassets/stub64.bin");
pub const STUB32: &[u8] = include_bytes!("../../../assets/runtime/java/modassets/stub32.bin");

const REDIR_PREFIX: [u8; 18] = [
    0x4D, 0x5A, 0x45, 0x52, // MZER
    0xE8, 0x00, 0x00, 0x00, 0x00, // call $+5
    0x5B, // pop rbx
    0x48, 0x83, 0xEB, 0x09, // sub rbx, 9
    0x53, // push rbx
    0x48, 0x81, 0xC3, // add rbx, imm32 (total) -- completed below
];

fn u16_le(b: &[u8], off: usize) -> Option<u16> {
    b.get(off..off + 2)
        .map(|s| u16::from_le_bytes([s[0], s[1]]))
}
fn u32_le(b: &[u8], off: usize) -> Option<u32> {
    b.get(off..off + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}
fn put_u32(b: &mut [u8], off: usize, v: u32) {
    b[off..off + 4].copy_from_slice(&v.to_le_bytes());
}

/// Convert a native PE image to shellcode using the supplied reflective loader stubs.
/// Returns `(shellcode, log_messages)`.
pub fn convert_pe_to_shellcode(
    pe: &[u8],
    append: &[u8],
    stub64: &[u8],
    stub32: &[u8],
) -> Result<(Vec<u8>, Vec<String>), String> {
    let mut log = Vec::new();
    if pe.len() < 64 || &pe[..2] != b"MZ" {
        return Err("not a PE file (bad MZ)".into());
    }
    let lfanew = u32_le(pe, 0x3c).ok_or("bad PE header")? as usize;
    if lfanew + 24 > pe.len() || &pe[lfanew..lfanew + 4] != b"PE\0\0" {
        return Err("bad PE signature".into());
    }
    let machine = u16_le(pe, lfanew + 4).unwrap_or(0);
    let nsec = u16_le(pe, lfanew + 6).unwrap_or(0) as usize;
    let optsize = u16_le(pe, lfanew + 20).unwrap_or(0) as usize;
    let opt = lfanew + 24;
    if opt + optsize > pe.len() {
        return Err("optional header out of range".into());
    }
    let magic = u16_le(pe, opt).unwrap_or(0);
    let pe64 = match magic {
        0x20b => true,
        0x10b => false,
        other => return Err(format!("unsupported optional header magic 0x{other:x}")),
    };
    let dd = opt + if pe64 { 112 } else { 96 };
    if (machine == 0x8664) != pe64 {
        return Err("machine/optional-header mismatch".into());
    }
    if dd + 16 * 8 > opt + optsize {
        return Err("data directories out of range".into());
    }
    let reloc_rva = u32_le(pe, dd + 5 * 8).unwrap_or(0);
    let tls_rva = u32_le(pe, dd + 9 * 8).unwrap_or(0);
    let com_rva = u32_le(pe, dd + 14 * 8).unwrap_or(0);
    if reloc_rva == 0 {
        return Err("The PE must have relocations!".into());
    }
    if com_rva != 0 {
        return Err(".NET applications are not supported (use dotnet mode)".into());
    }
    if tls_rva != 0 {
        log.push("[WARNING] This application has TLS callbacks, which are not supported!".into());
    }
    let size_of_image = u32_le(pe, opt + 56).unwrap_or(0) as usize;
    let size_of_headers = u32_le(pe, opt + 60).unwrap_or(0) as usize;
    let sect_align = u32_le(pe, opt + 32).unwrap_or(0) as usize;
    let subsys = u16_le(pe, opt + 68).unwrap_or(0);
    if subsys != 2 {
        log.push(
            "[WARNING] This is a console application! The recommended subsystem is GUI.".into(),
        );
    }
    if size_of_image == 0 || size_of_image > 512 * 1024 * 1024 {
        return Err("invalid SizeOfImage".into());
    }
    log.push(format!("[*] This is a x{} exe", if pe64 { 64 } else { 32 }));
    let stub = if pe64 { stub64 } else { stub32 };
    if stub.is_empty() {
        return Err(format!("missing stub{}.bin", if pe64 { 64 } else { 32 }));
    }

    let mut img = vec![0u8; size_of_image];
    for i in 0..nsec {
        let sh = opt + optsize + i * 40;
        if sh + 40 > pe.len() {
            break;
        }
        let vaddr = u32_le(pe, sh + 12).unwrap_or(0) as usize;
        let rsize = u32_le(pe, sh + 16).unwrap_or(0) as usize;
        let raddr = u32_le(pe, sh + 20).unwrap_or(0) as usize;
        if vaddr < size_of_image && rsize > 0 && raddr < pe.len() {
            let avail = pe.len() - raddr;
            let mut copy = rsize.min(avail);
            if vaddr + copy > size_of_image {
                copy = size_of_image - vaddr;
            }
            img[vaddr..vaddr + copy].copy_from_slice(&pe[raddr..raddr + copy]);
        }
    }
    if size_of_headers > 0 {
        let h = size_of_headers.min(pe.len()).min(size_of_image);
        img[..h].copy_from_slice(&pe[..h]);
    }

    let total = size_of_image + append.len();
    let mut out = vec![0u8; total + stub.len()];
    out[..size_of_image].copy_from_slice(&img);
    if !append.is_empty() {
        out[size_of_image..total].copy_from_slice(append);
    }
    out[total..].copy_from_slice(stub);
    let prefix_len = REDIR_PREFIX.len();
    out[..prefix_len].copy_from_slice(&REDIR_PREFIX);
    // Layout: prefix(18) + imm32(total) + FF D3 C3.
    out[18..22].copy_from_slice(&(total as u32).to_le_bytes());
    out[22..25].copy_from_slice(&[0xFF, 0xD3, 0xC3]);
    for i in 0..nsec {
        let sh = opt + optsize + i * 40;
        if sh + 40 > pe.len() {
            break;
        }
        let vsize = u32_le(pe, sh + 8).unwrap_or(0) as usize;
        let vaddr = u32_le(pe, sh + 12).unwrap_or(0);
        let align = sect_align.max(1);
        let mut vs = vsize.div_ceil(align) * align;
        if vaddr as usize + vs > size_of_image {
            vs = vsize;
        }
        put_u32(&mut out, sh + 8, vs as u32);
        put_u32(&mut out, sh + 12, vaddr);
        put_u32(&mut out, sh + 16, vs as u32);
        put_u32(&mut out, sh + 20, vaddr);
    }
    Ok((out, log))
}

/// Convert using the stubs bundled into the binary (`s64.dat` / `s32.dat` sources).
pub fn convert_pe(pe: &[u8], append: &[u8]) -> Result<(Vec<u8>, Vec<String>), String> {
    convert_pe_to_shellcode(pe, append, STUB64, STUB32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minimal_pe64() -> Vec<u8> {
        let mut pe = vec![0u8; 0x400];
        pe[0] = b'M';
        pe[1] = b'Z';
        put_u32(&mut pe, 0x3c, 0x80); // e_lfanew
        pe[0x80..0x84].copy_from_slice(b"PE\0\0");
        // machine AMD64, 1 section, optional header size 0xF0
        pe[0x84..0x86].copy_from_slice(&0x8664u16.to_le_bytes());
        pe[0x86..0x88].copy_from_slice(&1u16.to_le_bytes());
        pe[0x94..0x96].copy_from_slice(&0xF0u16.to_le_bytes());
        let opt = 0x80 + 24;
        pe[opt..opt + 2].copy_from_slice(&0x20bu16.to_le_bytes()); // PE32+
        put_u32(&mut pe, opt + 16, 0x1000); // AddressOfEntryPoint
        put_u32(&mut pe, opt + 32, 0x1000); // SectionAlignment
        put_u32(&mut pe, opt + 56, 0x2000); // SizeOfImage
        put_u32(&mut pe, opt + 60, 0x200); // SizeOfHeaders
        put_u32(&mut pe, opt + 108, 16); // NumberOfRvaAndSizes
        let dd = opt + 112;
        put_u32(&mut pe, dd + 5 * 8, 0x1800); // reloc RVA
        put_u32(&mut pe, dd + 5 * 8 + 4, 0x20); // reloc size
                                                // section header at opt+0xF0: .text VA 0x1000, raw 0x400, raw size 0x200
        let sh = opt + 0xF0;
        pe[sh..sh + 5].copy_from_slice(b".text");
        put_u32(&mut pe, sh + 8, 0x200); // VirtualSize
        put_u32(&mut pe, sh + 12, 0x1000); // VirtualAddress
        put_u32(&mut pe, sh + 16, 0x200); // SizeOfRawData
        put_u32(&mut pe, sh + 20, 0x400); // PointerToRawData
        pe
    }

    #[test]
    fn converts_pe64_with_bundled_stub() {
        let pe = minimal_pe64();
        let (sc, log) = convert_pe(&pe, &[]).expect("convert");
        assert_eq!(&sc[..4], b"MZER");
        assert_eq!(sc.len(), 0x2000 + STUB64.len());
        assert_eq!(&sc[0x2000..], STUB64);
        assert!(log.iter().any(|l| l.contains("x64")));
        // section headers normalized to virtual layout
        let opt = 0x80 + 24;
        let sh = opt + 0xF0;
        assert_eq!(u32_le(&sc, sh + 16).unwrap(), 0x1000);
        assert_eq!(u32_le(&sc, sh + 20).unwrap(), 0x1000);
    }

    #[test]
    fn rejects_dotnet_and_missing_relocs() {
        let mut pe = minimal_pe64();
        let dd = 0x80 + 24 + 112;
        put_u32(&mut pe, dd + 14 * 8, 0x1000); // COM descriptor
        assert!(convert_pe(&pe, &[]).unwrap_err().contains(".NET"));
        let mut no_reloc = minimal_pe64();
        put_u32(&mut no_reloc, dd + 5 * 8, 0);
        assert!(convert_pe(&no_reloc, &[])
            .unwrap_err()
            .contains("relocations"));
    }

    #[test]
    fn rejects_bad_signatures() {
        assert!(convert_pe(b"not a pe", &[]).is_err());
    }
}
