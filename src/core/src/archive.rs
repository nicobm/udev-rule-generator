//! Lectura y escritura de ZIP, TAR y GZIP en Rust puro.
//!
//! Implementa lo necesario para las copias de seguridad `.tar.gz` y los
//! paquetes de reglas `.zip`/`.tar.gz`: inflado DEFLATE (bloques almacenados,
//! fijos y dinámicos), CRC-32, cabeceras TAR/GNU y ZIP clásico.

pub const CRC_MASK: u32 = 0xEDB8_8320;

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (CRC_MASK & mask);
        }
    }
    !crc
}

/// Descomprime un flujo GZIP.
pub fn gunzip(data: &[u8]) -> Result<Vec<u8>, String> {
    if !data.starts_with(&[0x1f, 0x8b]) {
        return Err("no es GZIP".to_string());
    }
    let mut output = Vec::new();
    let mut position = 0usize;
    loop {
        if position + 10 > data.len() {
            return Err("cabecera GZIP incompleta".to_string());
        }
        let header = &data[position..];
        if header[0] != 0x1f || header[1] != 0x8b || header[2] != 8 {
            return Err("cabecera GZIP no válida".to_string());
        }
        let flags = header[3];
        if flags & 0xE0 != 0 {
            return Err("flags GZIP no válidas".to_string());
        }
        let mut cursor = position + 10;
        if flags & 0x04 != 0 {
            if cursor + 2 > data.len() {
                return Err("GZIP truncado".to_string());
            }
            let extra = usize::from(u16::from_le_bytes([data[cursor], data[cursor + 1]]));
            cursor += 2 + extra;
            if cursor > data.len() {
                return Err("GZIP truncado".to_string());
            }
        }
        for flag in [0x08u8, 0x10u8] {
            if flags & flag != 0 {
                while cursor < data.len() && data[cursor] != 0 {
                    cursor += 1;
                }
                if cursor >= data.len() {
                    return Err("GZIP truncado".to_string());
                }
                cursor += 1;
            }
        }
        if flags & 0x02 != 0 {
            cursor += 2;
            if cursor > data.len() {
                return Err("GZIP truncado".to_string());
            }
        }
        let (member, consumed) = inflate(&data[cursor..])?;
        cursor += consumed;
        if cursor + 8 > data.len() {
            return Err("GZIP truncado".to_string());
        }
        let expected_crc = u32::from_le_bytes([
            data[cursor],
            data[cursor + 1],
            data[cursor + 2],
            data[cursor + 3],
        ]);
        let expected_size = u32::from_le_bytes([
            data[cursor + 4],
            data[cursor + 5],
            data[cursor + 6],
            data[cursor + 7],
        ]) as usize;
        if crc32(&member) != expected_crc || member.len() != expected_size {
            return Err("GZIP corrupto".to_string());
        }
        output.extend_from_slice(&member);
        position = cursor + 8;
        if position == data.len() {
            break;
        }
        if position + 2 > data.len() || data[position] != 0x1f || data[position + 1] != 0x8b {
            return Err("datos tras GZIP no válidos".to_string());
        }
    }
    Ok(output)
}

/// Comprime como GZIP usando bloques DEFLATE almacenados (válido y simple).
pub fn gzip(data: &[u8]) -> Vec<u8> {
    let mut output = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0xff];
    if data.is_empty() {
        output.extend_from_slice(&[0x01, 0, 0, 0xff, 0xff]);
    } else {
        let mut chunks = data.chunks(65_535).peekable();
        while let Some(chunk) = chunks.next() {
            let last = chunks.peek().is_none();
            output.push(if last { 0x01 } else { 0x00 });
            let len = chunk.len() as u16;
            output.extend_from_slice(&len.to_le_bytes());
            output.extend_from_slice(&(!len).to_le_bytes());
            output.extend_from_slice(chunk);
        }
    }
    output.extend_from_slice(&crc32(data).to_le_bytes());
    output.extend_from_slice(&(data.len() as u32).to_le_bytes());
    output
}

struct BitReader<'a> {
    data: &'a [u8],
    position: usize,
    bit: u8,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            position: 0,
            bit: 0,
        }
    }

    fn read_bit(&mut self) -> Result<u32, String> {
        let byte = *self
            .data
            .get(self.position)
            .ok_or_else(|| "DEFLATE truncado".to_string())?;
        let value = u32::from((byte >> self.bit) & 1);
        self.bit += 1;
        if self.bit == 8 {
            self.bit = 0;
            self.position += 1;
        }
        Ok(value)
    }

    fn read_bits(&mut self, count: u8) -> Result<u32, String> {
        let mut value = 0u32;
        for index in 0..count {
            value |= self.read_bit()? << index;
        }
        Ok(value)
    }

    fn align(&mut self) {
        if self.bit != 0 {
            self.bit = 0;
            self.position += 1;
        }
    }

    fn consumed(&self) -> usize {
        self.position + usize::from(self.bit != 0)
    }

    fn read_byte(&mut self) -> Result<u8, String> {
        let byte = *self
            .data
            .get(self.position)
            .ok_or_else(|| "DEFLATE truncado".to_string())?;
        self.position += 1;
        Ok(byte)
    }
}

struct Huffman {
    symbols: Vec<(u16, u8, u16)>,
}

impl Huffman {
    fn new(lengths: &[u8]) -> Result<Self, String> {
        if lengths.iter().any(|&length| length > 15) {
            return Err("longitud Huffman no válida".to_string());
        }
        let mut counts = [0u32; 16];
        for &length in lengths {
            if length > 0 {
                counts[length as usize] += 1;
            }
        }
        let mut next = [0u32; 16];
        let mut code = 0u32;
        for bits in 1..=15 {
            code = (code + counts[bits - 1]) << 1;
            next[bits] = code;
        }
        let mut symbols = Vec::with_capacity(lengths.len());
        for (symbol, &length) in lengths.iter().enumerate() {
            if length > 0 {
                let assigned = next[length as usize];
                next[length as usize] += 1;
                symbols.push((assigned as u16, length, symbol as u16));
            }
        }
        Ok(Self { symbols })
    }

    fn decode(&self, reader: &mut BitReader<'_>) -> Result<u16, String> {
        let mut code = 0u32;
        for length in 1..=15u8 {
            code = (code << 1) | reader.read_bit()?;
            if let Some((_, _, symbol)) = self
                .symbols
                .iter()
                .find(|(assigned, len, _)| *len == length && u32::from(*assigned) == code)
            {
                return Ok(*symbol);
            }
        }
        Err("código Huffman no válido".to_string())
    }
}

const LENGTH_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115,
    131, 163, 195, 227, 258,
];
const LENGTH_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];
const CODE_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

/// Infla un flujo DEFLATE crudo y devuelve los bytes y el tamaño consumido.
pub fn inflate(data: &[u8]) -> Result<(Vec<u8>, usize), String> {
    let mut reader = BitReader::new(data);
    let mut output = Vec::new();
    loop {
        let final_block = reader.read_bit()? == 1;
        let kind = reader.read_bits(2)?;
        match kind {
            0 => {
                reader.align();
                let lo = reader.read_byte()?;
                let hi = reader.read_byte()?;
                let len = u16::from_le_bytes([lo, hi]);
                let nlo = reader.read_byte()?;
                let nhi = reader.read_byte()?;
                let nlen = u16::from_le_bytes([nlo, nhi]);
                if len != !nlen {
                    return Err("bloque almacenado corrupto".to_string());
                }
                for _ in 0..len {
                    output.push(reader.read_byte()?);
                }
            }
            1 => {
                let mut lengths = [0u8; 288];
                lengths[..144].fill(8);
                lengths[144..256].fill(9);
                lengths[256..280].fill(7);
                lengths[280..].fill(8);
                let mut dist = [5u8; 32];
                dist[30] = 5;
                decode_block(&mut reader, &mut output, &lengths, &dist)?;
            }
            2 => {
                let hlit = reader.read_bits(5)? as usize + 257;
                let hdist = reader.read_bits(5)? as usize + 1;
                let hclen = reader.read_bits(4)? as usize + 4;
                let mut code_lengths = [0u8; 19];
                for &index in CODE_ORDER.iter().take(hclen) {
                    code_lengths[index] = reader.read_bits(3)? as u8;
                }
                let code_huffman = Huffman::new(&code_lengths)?;
                let mut lengths = Vec::with_capacity(hlit + hdist);
                while lengths.len() < hlit + hdist {
                    let symbol = code_huffman.decode(&mut reader)?;
                    match symbol {
                        0..=15 => lengths.push(symbol as u8),
                        16 => {
                            let previous = *lengths
                                .last()
                                .ok_or_else(|| "repetición Huffman no válida".to_string())?;
                            let repeat = reader.read_bits(2)? as usize + 3;
                            lengths.extend(std::iter::repeat_n(previous, repeat));
                        }
                        17 => {
                            let repeat = reader.read_bits(3)? as usize + 3;
                            lengths.extend(std::iter::repeat_n(0, repeat));
                        }
                        18 => {
                            let repeat = reader.read_bits(7)? as usize + 11;
                            lengths.extend(std::iter::repeat_n(0, repeat));
                        }
                        _ => return Err("longitud Huffman no válida".to_string()),
                    }
                    if lengths.len() > hlit + hdist {
                        return Err("tabla Huffman demasiado larga".to_string());
                    }
                }
                decode_block(
                    &mut reader,
                    &mut output,
                    &lengths[..hlit],
                    &lengths[hlit..],
                )?;
            }
            _ => return Err("tipo de bloque DEFLATE no válido".to_string()),
        }
        if final_block {
            break;
        }
    }
    Ok((output, reader.consumed()))
}

fn decode_block(
    reader: &mut BitReader<'_>,
    output: &mut Vec<u8>,
    literal_lengths: &[u8],
    distance_lengths: &[u8],
) -> Result<(), String> {
    let literal = Huffman::new(literal_lengths)?;
    let distance = Huffman::new(distance_lengths)?;
    loop {
        let symbol = literal.decode(reader)?;
        match symbol {
            0..=255 => output.push(symbol as u8),
            256 => return Ok(()),
            257..=285 => {
                let index = (symbol - 257) as usize;
                let extra = reader.read_bits(LENGTH_EXTRA[index])? as usize;
                let length = LENGTH_BASE[index] as usize + extra;
                let dist_symbol = distance.decode(reader)? as usize;
                if dist_symbol >= 30 {
                    return Err("distancia Huffman no válida".to_string());
                }
                let extra = reader.read_bits(DIST_EXTRA[dist_symbol])? as usize;
                let dist = DIST_BASE[dist_symbol] as usize + extra;
                if dist == 0 || dist > output.len() {
                    return Err("distancia DEFLATE fuera de rango".to_string());
                }
                let start = output.len() - dist;
                for index in 0..length {
                    let byte = output[start + index % dist];
                    output.push(byte);
                }
            }
            _ => return Err("símbolo de longitud no válido".to_string()),
        }
    }
}

/// Entrada de un archivo TAR.
#[derive(Debug, Clone)]
pub struct TarEntry {
    pub name: String,
    pub data: Vec<u8>,
    pub is_file: bool,
    pub is_dir: bool,
}

/// Lee un TAR (sin comprimir); acepta cabeceras USTAR/GNU y nombres largos.
pub fn read_tar(data: &[u8]) -> Result<Vec<TarEntry>, String> {
    let mut entries = Vec::new();
    let mut position = 0usize;
    let mut long_name: Option<String> = None;
    let mut pax_name: Option<String> = None;
    while position + 512 <= data.len() {
        let header = &data[position..position + 512];
        if header.iter().all(|&byte| byte == 0) {
            break;
        }
        let size = parse_tar_number(&header[124..136])? as usize;
        let typeflag = header[156];
        let content_start = position + 512;
        let content_end = content_start
            .checked_add(size)
            .ok_or_else(|| "TAR no válido".to_string())?;
        if content_end > data.len() {
            return Err("TAR truncado".to_string());
        }
        let content = &data[content_start..content_end];
        let padded = (size + 511) & !511;
        position = content_start
            .checked_add(padded)
            .ok_or_else(|| "TAR no válido".to_string())?;

        if typeflag == b'L' {
            let name = content
                .split(|&byte| byte == 0)
                .next()
                .unwrap_or(content);
            long_name = Some(String::from_utf8_lossy(name).into_owned());
            continue;
        }
        if typeflag == b'x' || typeflag == b'g' {
            if typeflag == b'x' {
                pax_name = parse_pax_path(content);
            }
            continue;
        }
        if typeflag == b'K' {
            continue;
        }
        let name = if let Some(name) = pax_name.take().or_else(|| long_name.take()) {
            name
        } else {
            let field = |slice: &[u8]| {
                slice
                    .split(|&byte| byte == 0)
                    .next()
                    .unwrap_or(slice)
                    .to_vec()
            };
            let raw_name = field(&header[0..100]);
            let mut name = String::from_utf8_lossy(&raw_name).into_owned();
            let prefix = field(&header[345..500]);
            if !prefix.is_empty() && (&header[257..262] == b"ustar") {
                let prefix = String::from_utf8_lossy(&prefix);
                name = format!("{prefix}/{name}");
            }
            name
        };
        let is_file = typeflag == 0 || typeflag == b'0' || typeflag == b'7';
        let is_dir = typeflag == b'5' || name.ends_with('/');
        entries.push(TarEntry {
            name,
            data: content.to_vec(),
            is_file,
            is_dir,
        });
    }
    Ok(entries)
}

fn parse_pax_path(content: &[u8]) -> Option<String> {
    let mut rest = content;
    while rest.len() > 2 {
        let space = rest.iter().position(|&byte| byte == b' ')?;
        let length = std::str::from_utf8(&rest[..space])
            .ok()?
            .parse::<usize>()
            .ok()?;
        if length <= space || length > rest.len() {
            return None;
        }
        let record = &rest[space + 1..length];
        let record = record.strip_suffix(b"\n").unwrap_or(record);
        if let Some(value) = record.strip_prefix(b"path=") {
            return Some(String::from_utf8_lossy(value).into_owned());
        }
        rest = &rest[length..];
    }
    None
}

fn parse_tar_number(field: &[u8]) -> Result<u64, String> {
    if field.first().is_some_and(|&byte| byte & 0x80 != 0) {
        let mut value = u64::from(field[0] & 0x7f);
        for &byte in &field[1..] {
            value = value
                .checked_mul(256)
                .and_then(|value| value.checked_add(u64::from(byte)))
                .ok_or_else(|| "número TAR no válido".to_string())?;
        }
        return Ok(value);
    }
    let text: String = field
        .iter()
        .copied()
        .take_while(|&byte| byte != 0)
        .map(char::from)
        .collect();
    let text = text.trim();
    if text.is_empty() {
        return Ok(0);
    }
    u64::from_str_radix(text, 8).map_err(|_| "número TAR no válido".to_string())
}

/// Lee un TAR.GZ o un TAR sin comprimir.
pub fn read_tar_auto(data: &[u8]) -> Result<Vec<TarEntry>, String> {
    if data.starts_with(&[0x1f, 0x8b]) {
        read_tar(&gunzip(data)?)
    } else {
        read_tar(data)
    }
}

/// Crea un TAR.GZ con los archivos indicados.
pub fn create_tar_gz(entries: &[(&str, &[u8])], mtime: u64) -> Vec<u8> {
    let mut tar = Vec::new();
    for (name, content) in entries {
        add_tar_file(&mut tar, name, content, mtime);
    }
    tar.extend_from_slice(&[0u8; 1024]);
    gzip(&tar)
}

fn add_tar_file(tar: &mut Vec<u8>, name: &str, content: &[u8], mtime: u64) {
    if name.len() > 100 {
        let long_name = format!("{name}\0");
        add_tar_header(tar, "././@LongLink", long_name.as_bytes(), b'L', 0);
        tar.extend_from_slice(long_name.as_bytes());
        let padding = (512 - long_name.len() % 512) % 512;
        tar.extend(std::iter::repeat_n(0u8, padding));
    }
    let short_name = &name[..name.len().min(100)];
    add_tar_header(tar, short_name, content, b'0', mtime);
    tar.extend_from_slice(content);
    let padding = (512 - content.len() % 512) % 512;
    tar.extend(std::iter::repeat_n(0u8, padding));
}

fn add_tar_header(tar: &mut Vec<u8>, name: &str, content: &[u8], typeflag: u8, mtime: u64) {
    let mut header = [0u8; 512];
    let name_bytes = name.as_bytes();
    header[..name_bytes.len()].copy_from_slice(name_bytes);
    write_octal(&mut header[100..108], 0o644);
    write_octal(&mut header[108..116], 0);
    write_octal(&mut header[116..124], 0);
    write_octal(&mut header[124..136], content.len() as u64);
    write_octal(&mut header[136..148], mtime);
    header[148..156].fill(b' ');
    header[156] = typeflag;
    header[257..263].copy_from_slice(b"ustar\0");
    header[263..265].copy_from_slice(b"00");
    let checksum: u32 = header.iter().map(|&byte| u32::from(byte)).sum();
    let checksum = format!("{checksum:06o}\0 ");
    header[148..156].copy_from_slice(checksum.as_bytes());
    tar.extend_from_slice(&header);
}

fn write_octal(field: &mut [u8], value: u64) {
    let width = field.len() - 1;
    let text = format!("{:0width$o}", value, width = width);
    field[..width].copy_from_slice(text.as_bytes());
    field[width] = 0;
}

/// Entrada de un archivo ZIP.
#[derive(Debug, Clone)]
pub struct ZipEntry {
    pub name: String,
    pub data: Vec<u8>,
    pub is_dir: bool,
}

impl ZipEntry {
    pub fn size(&self) -> usize {
        self.data.len()
    }
}

/// Lee un ZIP clásico (métodos almacenado y DEFLATE).
pub fn read_zip(data: &[u8]) -> Result<Vec<ZipEntry>, String> {
    if data.len() < 22 {
        return Err("ZIP truncado".to_string());
    }
    let eocd = find_eocd(data).ok_or_else(|| "ZIP sin directorio central".to_string())?;
    let entries_total = u16::from_le_bytes([data[eocd + 10], data[eocd + 11]]) as usize;
    let cd_size =
        u32::from_le_bytes(data[eocd + 12..eocd + 16].try_into().unwrap()) as usize;
    let cd_offset =
        u32::from_le_bytes(data[eocd + 16..eocd + 20].try_into().unwrap()) as usize;
    if cd_offset + cd_size > data.len() {
        return Err("directorio central ZIP truncado".to_string());
    }
    let mut entries = Vec::with_capacity(entries_total);
    let mut cursor = cd_offset;
    for _ in 0..entries_total {
        if cursor + 46 > data.len() || data[cursor..cursor + 4] != [0x50, 0x4b, 0x01, 0x02] {
            return Err("entrada central ZIP no válida".to_string());
        }
        let flags = u16::from_le_bytes([data[cursor + 8], data[cursor + 9]]);
        let method = u16::from_le_bytes([data[cursor + 10], data[cursor + 11]]);
        let compressed =
            u32::from_le_bytes(data[cursor + 20..cursor + 24].try_into().unwrap()) as usize;
        let uncompressed =
            u32::from_le_bytes(data[cursor + 24..cursor + 28].try_into().unwrap()) as usize;
        let name_len = u16::from_le_bytes([data[cursor + 28], data[cursor + 29]]) as usize;
        let extra_len = u16::from_le_bytes([data[cursor + 30], data[cursor + 31]]) as usize;
        let comment_len = u16::from_le_bytes([data[cursor + 32], data[cursor + 33]]) as usize;
        let external = u32::from_le_bytes(data[cursor + 38..cursor + 42].try_into().unwrap());
        let local_offset =
            u32::from_le_bytes(data[cursor + 42..cursor + 46].try_into().unwrap()) as usize;
        let name_start = cursor + 46;
        let name_end = name_start + name_len;
        if name_end > data.len() {
            return Err("nombre ZIP truncado".to_string());
        }
        let name = if flags & 0x0800 != 0
            || std::str::from_utf8(&data[name_start..name_end]).is_ok()
        {
            String::from_utf8_lossy(&data[name_start..name_end]).into_owned()
        } else {
            data[name_start..name_end]
                .iter()
                .map(|&byte| char::from(byte))
                .collect()
        };
        cursor = name_end + extra_len + comment_len;
        if local_offset + 30 > data.len()
            || data[local_offset..local_offset + 4] != [0x50, 0x4b, 0x03, 0x04]
        {
            return Err("cabecera local ZIP no válida".to_string());
        }
        let local_name_len =
            u16::from_le_bytes([data[local_offset + 26], data[local_offset + 27]]) as usize;
        let local_extra_len =
            u16::from_le_bytes([data[local_offset + 28], data[local_offset + 29]]) as usize;
        let data_start = local_offset + 30 + local_name_len + local_extra_len;
        let data_end = data_start
            .checked_add(compressed)
            .ok_or_else(|| "ZIP no válido".to_string())?;
        if data_end > data.len() {
            return Err("datos ZIP truncados".to_string());
        }
        let compressed_data = &data[data_start..data_end];
        let content = match method {
            0 => compressed_data.to_vec(),
            8 => {
                let (inflated, _) = inflate(compressed_data)?;
                inflated
            }
            _ => return Err("método de compresión ZIP no soportado".to_string()),
        };
        if content.len() != uncompressed {
            return Err("tamaño ZIP no coincide".to_string());
        }
        let is_dir = name.ends_with('/') || (external >> 16) & 0xF000 == 0x4000;
        entries.push(ZipEntry {
            name,
            data: content,
            is_dir,
        });
    }
    Ok(entries)
}

fn find_eocd(data: &[u8]) -> Option<usize> {
    let minimum = data.len().saturating_sub(22 + 65_535);
    let mut index = data.len() - 22;
    loop {
        if data[index..index + 4] == [0x50, 0x4b, 0x05, 0x06] {
            let comment = u16::from_le_bytes([data[index + 20], data[index + 21]]) as usize;
            if index + 22 + comment <= data.len() {
                return Some(index);
            }
        }
        if index == minimum {
            break;
        }
        index -= 1;
    }
    None
}

/// Crea un ZIP almacenado (sin compresión) para pruebas y paquetes internos.
pub fn create_stored_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut output = Vec::new();
    let mut central = Vec::new();
    for (name, content) in entries {
        let offset = output.len() as u32;
        let crc = crc32(content);
        let name_bytes = name.as_bytes();
        let name_len = name_bytes.len() as u16;
        let size = content.len() as u32;
        output.extend_from_slice(&[0x50, 0x4b, 0x03, 0x04]);
        output.extend_from_slice(&20u16.to_le_bytes());
        output.extend_from_slice(&0x0800u16.to_le_bytes());
        output.extend_from_slice(&0u16.to_le_bytes());
        output.extend_from_slice(&0u16.to_le_bytes());
        output.extend_from_slice(&0u16.to_le_bytes());
        output.extend_from_slice(&crc.to_le_bytes());
        output.extend_from_slice(&size.to_le_bytes());
        output.extend_from_slice(&size.to_le_bytes());
        output.extend_from_slice(&name_len.to_le_bytes());
        output.extend_from_slice(&0u16.to_le_bytes());
        output.extend_from_slice(name_bytes);
        output.extend_from_slice(content);

        central.extend_from_slice(&[0x50, 0x4b, 0x01, 0x02]);
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0x0800u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&name_len.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name_bytes);
    }
    let central_offset = output.len() as u32;
    let central_size = central.len() as u32;
    output.extend_from_slice(&central);
    output.extend_from_slice(&[0x50, 0x4b, 0x05, 0x06]);
    output.extend_from_slice(&0u16.to_le_bytes());
    output.extend_from_slice(&0u16.to_le_bytes());
    output.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    output.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    output.extend_from_slice(&central_size.to_le_bytes());
    output.extend_from_slice(&central_offset.to_le_bytes());
    output.extend_from_slice(&0u16.to_le_bytes());
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gzip_round_trip() {
        let data = b"hola mundo, hola mundo".repeat(100);
        let compressed = gzip(&data);
        assert_eq!(gunzip(&compressed).unwrap(), data);
    }

    #[test]
    fn tar_gz_round_trip() {
        let long_name = format!("rules/{}.rules", "x".repeat(120));
        let archive = create_tar_gz(
            &[
                ("manifest.json", b"{}"),
                ("rules/10-x.rules", b"ACTION!=\"remove\""),
                (&long_name, b"ACTION!=\"remove\", TAG+=\"uaccess\"\n"),
            ],
            123,
        );
        let entries = read_tar_auto(&archive).unwrap();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].name, "manifest.json");
        assert_eq!(entries[1].data, b"ACTION!=\"remove\"");
        assert!(entries[1].is_file);
        assert_eq!(entries[2].name, long_name);
    }


    #[test]
    fn inflates_dynamic_huffman_gzip_and_zip() {
    const DYNAMIC_GZIP: &[u8] = &[
        0x1f, 0x8b, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0xff, 0xb5, 0x55,
        0xb1, 0x6e, 0xc2, 0x30, 0x10, 0xdd, 0xfd, 0x15, 0xe0, 0x11, 0x18, 0x52,
        0x89, 0xb2, 0x79, 0x08, 0x60, 0x55, 0x29, 0x25, 0x41, 0xd8, 0x20, 0x31,
        0x21, 0x4a, 0x2c, 0x35, 0x43, 0x01, 0x25, 0xa5, 0x0c, 0x88, 0x7f, 0xc7,
        0x0b, 0x08, 0xec, 0xf3, 0x39, 0x4e, 0xd5, 0x2d, 0xf1, 0xd9, 0x77, 0xef,
        0xbd, 0xf3, 0xf3, 0x89, 0xc5, 0x50, 0xac, 0x84, 0xe4, 0x53, 0xc6, 0xe8,
        0xb1, 0xfa, 0xa4, 0xbd, 0x96, 0x8c, 0xdf, 0xba, 0xfa, 0x7b, 0xb3, 0xdd,
        0xaa, 0xaa, 0xd2, 0xff, 0xc2, 0xda, 0xc1, 0xd3, 0xe5, 0x39, 0x19, 0xaf,
        0x93, 0x74, 0xb6, 0x90, 0xeb, 0xf7, 0x4c, 0x07, 0x93, 0xd1, 0xe4, 0xc2,
        0xe8, 0x0b, 0x1a, 0x23, 0xf7, 0x44, 0x42, 0x67, 0x2a, 0x76, 0x87, 0xe3,
        0x8f, 0xde, 0x3f, 0xcd, 0xc6, 0x9c, 0xd1, 0x68, 0x30, 0x88, 0x82, 0x4b,
        0xc5, 0x23, 0x99, 0x64, 0x69, 0x9b, 0xd1, 0x52, 0x7d, 0xef, 0x7f, 0xd5,
        0xe3, 0xf9, 0xc7, 0x0a, 0xc0, 0x22, 0xc1, 0xd2, 0x9a, 0xfc, 0x51, 0x84,
        0xc4, 0x06, 0xd1, 0x6c, 0xc5, 0x27, 0x0e, 0x50, 0xe8, 0x09, 0x58, 0xb3,
        0x9e, 0x18, 0x49, 0x26, 0x7c, 0x9e, 0xf2, 0x0f, 0x0d, 0xe0, 0xab, 0xc8,
        0xcb, 0xcd, 0xa9, 0x63, 0x40, 0x08, 0x51, 0x2d, 0xb4, 0x39, 0x37, 0x3d,
        0xfd, 0xb7, 0x0f, 0x00, 0xe9, 0x15, 0xcf, 0xcc, 0x8a, 0x31, 0x01, 0x93,
        0xd9, 0x74, 0x6a, 0x8a, 0x0a, 0xdf, 0xfa, 0x58, 0xca, 0xb9, 0x38, 0x17,
        0xf9, 0x52, 0xed, 0xf2, 0x7d, 0x79, 0xd1, 0x91, 0xa8, 0xff, 0xaa, 0x60,
        0x72, 0x18, 0xdf, 0x5a, 0x3e, 0xb1, 0x34, 0x06, 0x21, 0x01, 0x65, 0xc2,
        0xcc, 0x87, 0x38, 0xdf, 0xd9, 0xd4, 0x5a, 0x9a, 0x38, 0x02, 0x3e, 0x47,
        0xc0, 0xbe, 0x45, 0x29, 0xff, 0xc7, 0x0d, 0x77, 0xd2, 0xc2, 0xcd, 0x8d,
        0x21, 0xc1, 0x6d, 0xea, 0xc0, 0x11, 0x94, 0x90, 0x00, 0x25, 0x6c, 0x8c,
        0x7f, 0xbe, 0x32, 0x4f, 0xa8, 0x5d, 0x6d, 0x16, 0xde, 0x09, 0x85, 0x74,
        0xe2, 0x7e, 0xc6, 0x32, 0x41, 0x18, 0x52, 0x64, 0x28, 0x00, 0x00, 0x43,
        0xec, 0xed, 0x7f, 0xf0, 0x5c, 0xc2, 0x58, 0x32, 0xb8, 0xaa, 0x9a, 0x1b,
        0xeb, 0xbf, 0x86, 0xa4, 0xe9, 0x58, 0x01, 0x58, 0x78, 0x35, 0x85, 0x06,
        0xf5, 0x15, 0x98, 0x4a, 0x55, 0x14, 0x9f, 0x08, 0x00, 0x00,
    ];
    const DYNAMIC_ZIP: &[u8] = &[
        0x50, 0x4b, 0x03, 0x04, 0x14, 0x00, 0x00, 0x00, 0x08, 0x00, 0x68, 0x9b,
        0x9c, 0x5d, 0x98, 0x4a, 0x55, 0x14, 0x3c, 0x01, 0x00, 0x00, 0x9f, 0x08,
        0x00, 0x00, 0x19, 0x00, 0x00, 0x00, 0x72, 0x65, 0x70, 0x6f, 0x2f, 0x37,
        0x31, 0x2d, 0x73, 0x74, 0x65, 0x61, 0x6d, 0x2d, 0x69, 0x6e, 0x70, 0x75,
        0x74, 0x2e, 0x72, 0x75, 0x6c, 0x65, 0x73, 0xb5, 0x55, 0xb1, 0x6e, 0xc2,
        0x30, 0x10, 0xdd, 0xfd, 0x15, 0xe0, 0x11, 0x18, 0x52, 0x89, 0xb2, 0x79,
        0x08, 0x60, 0x55, 0x29, 0x25, 0x41, 0xd8, 0x20, 0x31, 0x21, 0x4a, 0x2c,
        0x35, 0x43, 0x01, 0x25, 0xa5, 0x0c, 0x88, 0x7f, 0xc7, 0x0b, 0x08, 0xec,
        0xf3, 0x39, 0x4e, 0xd5, 0x2d, 0xf1, 0xd9, 0x77, 0xef, 0xbd, 0xf3, 0xf3,
        0x89, 0xc5, 0x50, 0xac, 0x84, 0xe4, 0x53, 0xc6, 0xe8, 0xb1, 0xfa, 0xa4,
        0xbd, 0x96, 0x8c, 0xdf, 0xba, 0xfa, 0x7b, 0xb3, 0xdd, 0xaa, 0xaa, 0xd2,
        0xff, 0xc2, 0xda, 0xc1, 0xd3, 0xe5, 0x39, 0x19, 0xaf, 0x93, 0x74, 0xb6,
        0x90, 0xeb, 0xf7, 0x4c, 0x07, 0x93, 0xd1, 0xe4, 0xc2, 0xe8, 0x0b, 0x1a,
        0x23, 0xf7, 0x44, 0x42, 0x67, 0x2a, 0x76, 0x87, 0xe3, 0x8f, 0xde, 0x3f,
        0xcd, 0xc6, 0x9c, 0xd1, 0x68, 0x30, 0x88, 0x82, 0x4b, 0xc5, 0x23, 0x99,
        0x64, 0x69, 0x9b, 0xd1, 0x52, 0x7d, 0xef, 0x7f, 0xd5, 0xe3, 0xf9, 0xc7,
        0x0a, 0xc0, 0x22, 0xc1, 0xd2, 0x9a, 0xfc, 0x51, 0x84, 0xc4, 0x06, 0xd1,
        0x6c, 0xc5, 0x27, 0x0e, 0x50, 0xe8, 0x09, 0x58, 0xb3, 0x9e, 0x18, 0x49,
        0x26, 0x7c, 0x9e, 0xf2, 0x0f, 0x0d, 0xe0, 0xab, 0xc8, 0xcb, 0xcd, 0xa9,
        0x63, 0x40, 0x08, 0x51, 0x2d, 0xb4, 0x39, 0x37, 0x3d, 0xfd, 0xb7, 0x0f,
        0x00, 0xe9, 0x15, 0xcf, 0xcc, 0x8a, 0x31, 0x01, 0x93, 0xd9, 0x74, 0x6a,
        0x8a, 0x0a, 0xdf, 0xfa, 0x58, 0xca, 0xb9, 0x38, 0x17, 0xf9, 0x52, 0xed,
        0xf2, 0x7d, 0x79, 0xd1, 0x91, 0xa8, 0xff, 0xaa, 0x60, 0x72, 0x18, 0xdf,
        0x5a, 0x3e, 0xb1, 0x34, 0x06, 0x21, 0x01, 0x65, 0xc2, 0xcc, 0x87, 0x38,
        0xdf, 0xd9, 0xd4, 0x5a, 0x9a, 0x38, 0x02, 0x3e, 0x47, 0xc0, 0xbe, 0x45,
        0x29, 0xff, 0xc7, 0x0d, 0x77, 0xd2, 0xc2, 0xcd, 0x8d, 0x21, 0xc1, 0x6d,
        0xea, 0xc0, 0x11, 0x94, 0x90, 0x00, 0x25, 0x6c, 0x8c, 0x7f, 0xbe, 0x32,
        0x4f, 0xa8, 0x5d, 0x6d, 0x16, 0xde, 0x09, 0x85, 0x74, 0xe2, 0x7e, 0xc6,
        0x32, 0x41, 0x18, 0x52, 0x64, 0x28, 0x00, 0x00, 0x43, 0xec, 0xed, 0x7f,
        0xf0, 0x5c, 0xc2, 0x58, 0x32, 0xb8, 0xaa, 0x9a, 0x1b, 0xeb, 0xbf, 0x86,
        0xa4, 0xe9, 0x58, 0x01, 0x58, 0x78, 0x35, 0x85, 0x06, 0xf5, 0x15, 0x50,
        0x4b, 0x01, 0x02, 0x14, 0x03, 0x14, 0x00, 0x00, 0x00, 0x08, 0x00, 0x68,
        0x9b, 0x9c, 0x5d, 0x98, 0x4a, 0x55, 0x14, 0x3c, 0x01, 0x00, 0x00, 0x9f,
        0x08, 0x00, 0x00, 0x19, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x80, 0x01, 0x00, 0x00, 0x00, 0x00, 0x72, 0x65, 0x70,
        0x6f, 0x2f, 0x37, 0x31, 0x2d, 0x73, 0x74, 0x65, 0x61, 0x6d, 0x2d, 0x69,
        0x6e, 0x70, 0x75, 0x74, 0x2e, 0x72, 0x75, 0x6c, 0x65, 0x73, 0x50, 0x4b,
        0x05, 0x06, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x47, 0x00,
        0x00, 0x00, 0x73, 0x01, 0x00, 0x00, 0x00, 0x00,
    ];

        let unpacked = gunzip(DYNAMIC_GZIP).expect("gunzip dinámico");
        assert_eq!(unpacked.len(), 2207);
        assert_eq!(
            crate::hash::sha256_hex(&unpacked),
            "537c8eea70769d5e77819e36f0fa7ffabe2d1a3a106a6eb807da52d1087aa221"
        );
        let entries = read_zip(DYNAMIC_ZIP).expect("zip deflate");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "repo/71-steam-input.rules");
        assert_eq!(entries[0].data, unpacked);
    }

    #[test]
    fn inflates_fixed_huffman_gzip() {
        let compressed = [
            0x1f, 0x8b, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0xff, 0xcb, 0x48, 0xcd, 0xc9,
            0xc9, 0x57, 0xc8, 0xc0, 0x4e, 0x2a, 0x02, 0x00, 0x28, 0xfb, 0x8d, 0xca, 0x1e, 0x00,
            0x00, 0x00,
        ];
        assert_eq!(
            gunzip(&compressed).unwrap(),
            b"hello hello hello hello hello!"
        );
        let large = b"0123456789".repeat(20_000);
        assert_eq!(gunzip(&gzip(&large)).unwrap(), large);
    }


    #[test]
    fn reads_pax_extended_paths() {
        let body = "path=repo/deep/71-steam-rule.rules\n";
        let record = format!("{:02} {body}", body.len() + 3);
        let mut tar = Vec::new();
        add_tar_header(&mut tar, "PaxHeader", record.as_bytes(), b'x', 0);
        tar.extend_from_slice(record.as_bytes());
        let padding = (512 - record.len() % 512) % 512;
        tar.extend(std::iter::repeat_n(0u8, padding));
        add_tar_header(&mut tar, "truncated.rules", b"data", b'0', 0);
        tar.extend_from_slice(b"data");
        tar.extend(std::iter::repeat_n(0u8, 508));
        tar.extend_from_slice(&[0u8; 1024]);
        let entries = read_tar(&tar).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "repo/deep/71-steam-rule.rules");
        assert_eq!(entries[0].data, b"data");
    }

    #[test]
    fn zip_round_trip() {
        let archive = create_stored_zip(&[("repo/a.rules", b"data")]);
        let entries = read_zip(&archive).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "repo/a.rules");
        assert_eq!(entries[0].data, b"data");
    }
}
