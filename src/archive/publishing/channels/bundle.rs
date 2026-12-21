use super::{Channel, Error, Variant, json, renders};
use image::{
    DynamicImage, ImageDecoder,
    codecs::jpeg::{JpegDecoder, JpegEncoder},
};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    io::{Cursor, Write},
};
use zip::{ZipWriter, write::SimpleFileOptions};

pub(super) struct Bundle {
    pub manifest: Value,
    pub image: Vec<u8>,
    video: Option<Vec<u8>>,
    text: String,
    html: Option<String>,
}

fn crop(bytes: &[u8], channel: Channel, focus: u8) -> Result<(Vec<u8>, u32, u32), Error> {
    let decoder = JpegDecoder::new(Cursor::new(bytes)).map_err(|_| Error::Channel)?;
    let (w, h) = decoder.dimensions();
    if w != 1080 || !matches!(h, 1350 | 1920) {
        return Err(Error::Channel);
    }
    let (x, y) = match channel {
        Channel::Youtube | Channel::Tiktok => (9, 16),
        Channel::Pinterest => (2, 3),
        Channel::Newsletter => (16, 9),
    };
    let unit = (w / x).min(h / y);
    let (width, height) = (x * unit, y * unit);
    let offset = |d: u32| d * u32::from(focus) / 100;
    let photo = DynamicImage::from_decoder(decoder).map_err(|_| Error::Channel)?;
    let (dx, dy) = (w - width, h - height);
    // Keep rounding margins centered on the axis that fits.
    let (left, top) = if dx > dy {
        (offset(dx), dy / 2)
    } else {
        (dx / 2, offset(dy))
    };
    let frame = photo.crop_imm(left, top, width, height);
    let mut image = vec![];
    JpegEncoder::new_with_quality(&mut image, 92)
        .encode_image(&frame)
        .map_err(|_| Error::Channel)?;
    Ok((image, width, height))
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn newsletter(v: &Variant, link: Option<&str>) -> String {
    let anchor = link
        .map(|url| format!(r#"<p><a href="{}">Portfolio</a></p>"#, escape(url)))
        .unwrap_or_default();
    format!(
        r#"<!doctype html><meta charset="utf-8"><title>{0}</title>
<h1>{0}</h1><img src="image.jpg" width="600" alt="{1}" style="width:100%;max-width:600px;height:auto">
<p>{2}</p><p>{3}</p>{anchor}"#,
        escape(&v.title),
        escape(&v.alt),
        escape(&v.body).replace('\n', "<br>"),
        escape(&v.credit)
    )
}

pub(super) fn build(
    mut files: BTreeMap<String, Vec<u8>>,
    feed: bool,
    v: &Variant,
    url: Option<String>,
) -> Result<Bundle, Error> {
    let name = if feed {
        format!("portrait-{}.jpg", v.slide)
    } else {
        "cover.jpg".into()
    };
    let source = files.remove(&name).ok_or(Error::Channel)?;
    let (image, width, height) = crop(&source, v.channel, v.focus)?;
    let video = if v.channel.video() {
        let bytes = files
            .remove(if feed { "preview.mp4" } else { "final.mp4" })
            .ok_or(Error::Channel)?;
        if bytes.len() > 96 * 1024 * 1024 || bytes.get(4..8) != Some(b"ftyp") {
            return Err(Error::Channel);
        }
        Some(bytes)
    } else {
        None
    };
    let text = format!("{}\n\n{}\n\n{}", v.title, v.body, v.credit);
    let html = (v.channel == Channel::Newsletter).then(|| newsletter(v, url.as_deref()));
    let manifest = json!({
        "channel":v.channel,"title":v.title,"body":v.body,"credit":v.credit,"alt":v.alt,"link":url,
        "image":{"name":"image.jpg","width":width,"height":height,"sha256":renders::hash(&image)},
        "video":video.as_ref().map(|bytes|json!({"name":"video.mp4","aspect":"9:16","sha256":renders::hash(bytes)})),
        "html":html.as_ref().map(|s|renders::hash(s.as_bytes())),
    });
    Ok(Bundle {
        manifest,
        image,
        video,
        text,
        html,
    })
}

impl Bundle {
    pub(super) fn archive(self) -> Result<Vec<u8>, Error> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let mut add = |name: &str, bytes: &[u8]| -> Result<(), Error> {
            zip.start_file(
                name,
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored),
            )
            .map_err(|_| Error::Channel)?;
            zip.write_all(bytes).map_err(|_| Error::Channel)
        };
        add(
            "manifest.json",
            &serde_json::to_vec_pretty(&self.manifest).map_err(|_| Error::Channel)?,
        )?;
        add("post.txt", self.text.as_bytes())?;
        add(
            "alt.txt",
            self.manifest["alt"]
                .as_str()
                .ok_or(Error::Channel)?
                .as_bytes(),
        )?;
        if let Some(link) = self.manifest["link"].as_str() {
            add("link.txt", link.as_bytes())?
        }
        add("image.jpg", &self.image)?;
        if let Some(video) = self.video {
            add("video.mp4", &video)?
        }
        if let Some(html) = self.html {
            add("newsletter.html", html.as_bytes())?
        }
        Ok(zip.finish().map_err(|_| Error::Channel)?.into_inner())
    }
}

pub(super) fn example() -> Result<Vec<u8>, Error> {
    let sky = image::RgbImage::from_fn(1080, 1350, |x, y| {
        let (x, y) = (x as i32, y as i32);
        let color = if y > 980 - x / 4 && x > 640 || y > 815 + x / 3 && x < 450 {
            [31, 65, 68]
        } else if y > 736 {
            if (x - 680).abs() < 30 + (y - 736) / 4 && y % 14 < 3 {
                [243, 206, 149]
            } else {
                [70, 126, 133]
            }
        } else if y > 480 + x / 2 || y > 915 - x / 3 {
            [109, 138, 138]
        } else if (x - 680).pow(2) + (y - 570).pow(2) < 78 * 78 {
            [255, 247, 203]
        } else {
            [247, 166 + (y / 11) as u8, 129 + (y / 13) as u8]
        };
        image::Rgb(color)
    });
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, 92)
        .encode_image(&sky)
        .map_err(|_| Error::Channel)?;
    let v = Variant {
        expected: String::new(),
        channel: Channel::Newsletter,
        target: "demo".into(),
        title: "Przykład · O świcie nad zatoką".into(),
        body: "O piątej rano na wodzie nie było jeszcze łodzi. Przez kilka minut jedynym śladem ruchu był pas światła między skałami.".into(),
        credit: "Lightdesk · fikcyjny przykład".into(),
        alt: "Ilustracja słońca między skalistymi brzegami zatoki".into(),
        slide: 1,
        focus: 50,
        destination: None,
    };
    build(
        BTreeMap::from([("portrait-1.jpg".into(), jpeg)]),
        true,
        &v,
        None,
    )?
    .archive()
}
