use std::io::{self, Read};

pub const HEADER_SIZE: usize = 11;
const MAX_JPEG_SIZE: usize = 16 * 1024 * 1024;
const MAX_CAPS_SIZE: usize = 8192;

pub fn display_version(code: u16) -> String {
    if code < 1000 {
        code.to_string()
    } else {
        format!("{}.{}", code / 1000, code % 1000)
    }
}

#[derive(Clone, Debug)]
pub struct Caps {
    pub sizes: Vec<(u32, u32)>,
    pub max_zoom: f32,
}

impl Caps {
    pub fn parse(line: &str) -> Result<Self, &'static str> {
        let mut words = line.split_whitespace();
        if words.next() != Some("CAPS") {
            return Err("missing CAPS");
        }
        let mut sizes = None;
        let mut max_zoom = None;
        for word in words {
            if let Some(value) = word.strip_prefix("SIZES=") {
                let parsed = value
                    .split(',')
                    .map(|s| {
                        let (w, h) = s.split_once('x')?;
                        let (w, h) = (w.parse().ok()?, h.parse().ok()?);
                        if w == 0 || h == 0 {
                            None
                        } else {
                            Some((w, h))
                        }
                    })
                    .collect::<Option<Vec<_>>>()
                    .ok_or("invalid SIZES")?;
                if parsed.is_empty() {
                    return Err("empty SIZES");
                }
                sizes = Some(parsed);
            } else if let Some(value) = word.strip_prefix("MAX_ZOOM=") {
                let zoom: f32 = value.parse().map_err(|_| "invalid MAX_ZOOM")?;
                if !zoom.is_finite() || zoom < 1.0 {
                    return Err("invalid MAX_ZOOM");
                }
                max_zoom = Some(zoom);
            }
        }
        Ok(Self {
            sizes: sizes.ok_or("missing SIZES")?,
            max_zoom: max_zoom.ok_or("missing MAX_ZOOM")?,
        })
    }
}

pub fn read_caps(reader: &mut impl Read) -> io::Result<Caps> {
    let mut line = Vec::new();
    loop {
        let mut byte = [0];
        reader.read_exact(&mut byte)?;
        if byte[0] == b'\n' {
            break;
        }
        if line.len() >= MAX_CAPS_SIZE {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "CAPS too long"));
        }
        line.push(byte[0]);
    }
    let line = std::str::from_utf8(&line)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "CAPS is not UTF-8"))?;
    Caps::parse(line).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

#[derive(Debug)]
pub struct Frame {
    pub battery: u8,
    pub charging: u8,
    pub temperature: i8,
    pub wifi: u8,
    pub version: u16,
    pub update: bool,
    pub jpeg: Vec<u8>,
}

pub fn read_frame(reader: &mut impl Read) -> io::Result<Frame> {
    let mut h = [0; HEADER_SIZE];
    reader.read_exact(&mut h)?;
    let len = u32::from_be_bytes([h[7], h[8], h[9], h[10]]) as usize;
    if h[0] > 100 || h[1] > 2 || h[3] > 4 || h[6] > 1 || len == 0 || len > MAX_JPEG_SIZE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid frame header",
        ));
    }
    let mut jpeg = vec![0; len];
    reader.read_exact(&mut jpeg)?;
    Ok(Frame {
        battery: h[0],
        charging: h[1],
        temperature: h[2] as i8,
        wifi: h[3],
        version: u16::from_be_bytes([h[4], h[5]]),
        update: h[6] == 1,
        jpeg,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn caps_and_frames_follow_wire_format() {
        let mut data = b"CAPS SIZES=1280x720,640x480 MAX_ZOOM=4.0\n".to_vec();
        data.extend_from_slice(&[80, 1, 0xfd, 4, 1, 2, 1, 0, 0, 0, 3, 1, 2, 3]);
        let mut input = data.as_slice();
        let caps = read_caps(&mut input).unwrap();
        assert_eq!(caps.sizes, vec![(1280, 720), (640, 480)]);
        let f = read_frame(&mut input).unwrap();
        assert_eq!((f.temperature, f.version, f.update), (-3, 258, true));
        assert_eq!(f.jpeg, vec![1, 2, 3]);
    }
    #[test]
    fn invalid_inputs_are_rejected() {
        assert!(Caps::parse("CAPS SIZES=0x5 MAX_ZOOM=1").is_err());
        assert!(Caps::parse("CAPS SIZES=1x1 MAX_ZOOM=NaN").is_err());
        assert!(read_frame(&mut [0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 1].as_slice()).is_err());
    }

    #[test]
    fn version_codes_show_major_and_minor() {
        assert_eq!(display_version(1), "1");
        assert_eq!(display_version(1002), "1.2");
        assert_eq!(display_version(1010), "1.10");
    }
}
