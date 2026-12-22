//! Explorer caches icons by path, including across process restarts.
use std::{
    io::Write,
    path::{Path, PathBuf},
};

use image::{
    ExtendedColorType,
    codecs::ico::{IcoEncoder, IcoFrame},
};
use nyaterm_core::themes::appearance::AppIconColors;
use sha2::{Digest, Sha256};

pub(super) fn write(directory: &Path, colors: AppIconColors) -> anyhow::Result<PathBuf> {
    let mut frames = Vec::new();
    for size in [16, 20, 24, 32, 40, 48, 64, 128, 256] {
        let image = super::render_app_icon(super::MARK, colors, size, false)
            .ok_or_else(|| anyhow::anyhow!("invalid bundled application icon"))?;
        frames.push(IcoFrame::as_png(
            image.as_raw(),
            size,
            size,
            ExtendedColorType::Rgba8,
        )?);
    }
    let mut bytes = Vec::new();
    IcoEncoder::new(&mut bytes).encode_images(&frames)?;
    let digest = hex::encode(Sha256::digest(&bytes));
    let path = directory.join(format!("nyaterm-{digest}.ico"));
    if std::fs::read(&path).is_ok_and(|old| old == bytes) {
        return Ok(path);
    }
    std::fs::create_dir_all(directory)?;
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    file.write_all(&bytes)?;
    file.persist(&path)?;
    Ok(path)
}

#[test]
fn taskbar_icon_reuses_the_same_file_after_restart_and_changes_with_color() {
    use nyaterm_core::themes::appearance::AppIconColor;
    let dir = tempfile::tempdir().unwrap();
    let render = |color: AppIconColor| write(dir.path(), color.colors([0, 0])).unwrap();
    let violet = render(AppIconColor::Violet);
    let blue = render(AppIconColor::Blue);
    let black_gold = render(AppIconColor::BlackGold);
    assert_ne!(violet, blue);
    assert_ne!(violet, black_gold);
    let bytes = std::fs::read(&violet).unwrap();
    assert_eq!(&bytes[..6], &[0, 0, 1, 0, 9, 0]);
    let image = image::load_from_memory(&bytes).unwrap().into_rgba8();
    assert_eq!(image.dimensions(), (256, 256));
    assert_eq!(image[(128, 128)].0, [255; 4]);
    let gold_image = image::load_from_memory(&std::fs::read(&black_gold).unwrap())
        .unwrap()
        .into_rgba8();
    assert_eq!(gold_image[(128, 128)].0, [0xf5, 0xc4, 0x51, 0xff]);
    assert_eq!(render(AppIconColor::Violet), violet);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 3);
}
