use std::io::Write;

#[path = "src/icon.rs"]
#[allow(dead_code)]
mod icon;

fn png_encode(size: u32, rgba: &[u8]) -> Vec<u8> {
    let mut buf = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut buf, size, size);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().expect("png header");
        writer.write_image_data(rgba).expect("png data");
        writer.finish().expect("png finish");
    }
    buf
}

fn build_ico(accent: [u8; 3]) -> Vec<u8> {
    const SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];
    let images: Vec<(u32, Vec<u8>)> = SIZES
        .iter()
        .map(|&s| (s, png_encode(s, &icon::icon_rgba(s, accent))))
        .collect();

    let mut ico = Vec::new();
    ico.extend_from_slice(&0u16.to_le_bytes()); // reserved
    ico.extend_from_slice(&1u16.to_le_bytes()); // type = icon
    ico.extend_from_slice(&(images.len() as u16).to_le_bytes());

    let mut offset = 6 + 16 * images.len() as u32;
    for (size, data) in &images {
        let dim = if *size >= 256 { 0u8 } else { *size as u8 };
        ico.push(dim); // width
        ico.push(dim); // height
        ico.push(0); // palette
        ico.push(0); // reserved
        ico.extend_from_slice(&1u16.to_le_bytes()); // planes
        ico.extend_from_slice(&32u16.to_le_bytes()); // bpp
        ico.extend_from_slice(&(data.len() as u32).to_le_bytes());
        ico.extend_from_slice(&offset.to_le_bytes());
        offset += data.len() as u32;
    }
    for (_, data) in &images {
        ico.extend_from_slice(data);
    }
    ico
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/icon.rs");
    println!("cargo:rerun-if-env-changed=THE_SNAP_ACCENT");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    // Цвет иконки exe можно задать при сборке: THE_SNAP_ACCENT=#RRGGBB
    let accent = std::env::var("THE_SNAP_ACCENT")
        .ok()
        .and_then(|s| icon::parse_hex(&s))
        .unwrap_or(icon::DEFAULT_ACCENT);

    let out_dir = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let ico_path = out_dir.join("the-snap.ico");
    let mut f = std::fs::File::create(&ico_path).expect("create ico");
    f.write_all(&build_ico(accent)).expect("write ico");
    drop(f);

    let mut res = winresource::WindowsResource::new();
    res.set_icon(ico_path.to_str().unwrap());
    res.set("FileDescription", "The Snap — быстрый запуск программ по Alt+X");
    res.set("ProductName", "The Snap");
    res.set("OriginalFilename", "the-snap.exe");
    res.compile().expect("Не удалось скомпилировать ресурсы Windows");
}
