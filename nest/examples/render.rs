use std::error::Error;
use std::fs::File;
use std::io::BufWriter;

fn main() -> Result<(), Box<dyn Error>> {
    let url = std::env::args()
        .nth(1)
        .ok_or("usage: render <url> [out.png]")?;
    let out = std::env::args()
        .nth(2)
        .unwrap_or_else(|| "target/render.png".to_owned());

    let width = 1100u32;
    let height = 1000u32;

    let mut engine = nest_engine::Engine::load(&url)?;
    engine.resize(width, height);

    println!("title: {}", engine.title());
    println!("status: {}", engine.status);
    if let Some(note) = &engine.note {
        println!("note: {note}");
    }
    println!(
        "scripts: ran={} failed={} skipped={}",
        engine.scripts_run, engine.scripts_failed, engine.scripts_skipped
    );
    for line in &engine.script_log {
        println!("console: {line}");
    }
    for line in &engine.script_errors {
        eprintln!("script error: {line}");
    }

    let mut pixels = vec![0u32; (width * height) as usize];
    engine.paint(&mut pixels);

    let mut data = Vec::with_capacity(pixels.len() * 4);
    for pixel in pixels {
        data.push((pixel >> 16) as u8);
        data.push((pixel >> 8) as u8);
        data.push(pixel as u8);
        data.push(255);
    }

    let file = File::create(&out)?;
    let mut encoder = png::Encoder::new(BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(&data)?;

    println!("wrote {out} ({}x{}) for {url}", width, height);
    Ok(())
}
