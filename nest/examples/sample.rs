use std::error::Error;
use std::fs::File;
use std::io::BufWriter;

const PAGE: &str = r#"
<html><body>
<h1 id="headline">A big heading</h1>
<p>This is a paragraph with <b>bold text</b>, <i>slanted text</i> and a
<a href="https://example.com">link</a>. It is long enough to wrap onto more
than one line in a normal window, which tests the wrapping code and the word
spacing that follows it.</p>
<h2>Second heading</h2>
<ul>
<li>First item</li>
<li>Second item with more words</li>
</ul>
<p style="color:#aa0000; background-color:#ffeecc; padding:8px; text-align:center; max-width:400px; margin:10px auto;">A centered box with a light background.</p>
<hr>
<script>
  document.title = "Nest sample: JavaScript ran";
  document.getElementById("headline").textContent = "A big heading, changed by JavaScript";
  document.write("<p style=\"color:#006600\">This paragraph came from document.write.</p>");
  console.log("Nest sample: console.log works");
</script>
<p>Text after the rule.</p>
</body></html>
"#;

fn main() -> Result<(), Box<dyn Error>> {
    let width = 900u32;
    let height = 700u32;

    let mut engine = nest_engine::Engine::from_html(PAGE, "sample")?;
    engine.resize(width, height);

    println!("title: {}", engine.title());
    println!("scripts: ran={} failed={} skipped={}", engine.scripts_run, engine.scripts_failed, engine.scripts_skipped);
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

    let file = File::create("target/nest-sample.png")?;
    let mut encoder = png::Encoder::new(BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(&data)?;

    println!("wrote target/nest-sample.png");
    Ok(())
}
