use super::*;
use serde_json::json;

#[test]
fn confirmation_is_bound_to_the_exact_track_and_only_the_digest_persists() {
    let licensed = hash(b"licensed");
    let choice = |track: &[u8]| {
        serde_json::from_value::<Option<Choice>>(
            json!({"mode":"music","licensed_sha256":licensed,"mp3":STANDARD.encode(track)}),
        )
        .unwrap()
    };
    let mut music = choice(b"licensed");
    assert_eq!(take_music(&mut music).unwrap().unwrap(), b"licensed");
    assert_eq!(
        serde_json::to_value(&music).unwrap(),
        json!({"mode":"music","licensed_sha256":licensed})
    );
    assert!(take_music(&mut music).is_err());
    assert!(take_music(&mut choice(b"replacement")).is_err());
    for v in [
        json!({"mode":"music","mp3":"abcd"}),
        json!({"mode":"silent","mp3":"abcd"}),
        json!({"mode":"music","licensed_sha256":licensed,"path":"file"}),
    ] {
        assert!(serde_json::from_value::<Choice>(v).is_err());
    }
}

#[test]
fn verifies_the_actual_delivery_including_wrong_track_and_intentional_silence() -> Result<()> {
    let tools = std::env::var_os("LIGHTDESK_TEST_TOOLS")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::split_paths(&std::env::var_os("PATH")?)
                .find(|dir| dir.join("ffmpeg").is_file() && dir.join("ffprobe").is_file())
        });
    let Some(tools) = tools else {
        return Ok(());
    };
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    let engine = Engine {
        cinebase: root.clone(),
        cache: root.clone(),
        tools,
    };
    let source = root.join("picture.mp4");
    let mut cmd = engine.ffmpeg();
    cmd.args([
        "-f",
        "lavfi",
        "-i",
        "color=c=red:s=180x320:r=30:d=4",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=220:duration=4",
        "-c:v",
        "libx264",
        "-c:a",
        "aac",
    ])
    .arg(&source);
    engine.run(&root, cmd)?;
    let make = |frequency: u32, duration: u32| -> Result<_> {
        let dir = root.join(format!("{frequency}-{duration}"));
        fs::create_dir(&dir)?;
        let track = dir.join("test.mp3");
        let mut cmd = engine.ffmpeg();
        cmd.args([
            "-f",
            "lavfi",
            "-i",
            &format!("sine=frequency={frequency}:duration={duration}"),
        ])
        .arg(&track);
        engine.run(&dir, cmd)?;
        let bytes = fs::read(track)?;
        let choice = Choice::Music {
            licensed_sha256: hash(&bytes),
            mp3: None,
        };
        let files = engine.videos(&dir, &source, Some(&choice), Some(&bytes))?;
        assert_eq!(files["final.mp4"], fs::read(dir.join("final.mp4"))?);
        assert_ne!(files["preview.mp4"], files["final.mp4"]);
        crate::archive::publishing::artifacts::probe(&engine.tools, &files["final.mp4"])
            .map_err(|_| anyhow::anyhow!("unsupported final MP4"))?;
        Ok(dir)
    };
    let correct = make(440, 6)?;
    let wrong = make(880, 6)?;
    let expected = fs::read(correct.join("licensed.aac"))?;
    let verify = |path: &Path, reference: Option<&[u8]>| -> Result<()> {
        let check = tempfile::tempdir_in(&root)?;
        engine.verify_final(check.path(), path, reference)
    };
    verify(&correct.join("final.mp4"), Some(&expected))?;
    assert!(verify(&wrong.join("final.mp4"), Some(&expected)).is_err());
    assert!(verify(&correct.join("preview.mp4"), Some(&expected)).is_err());
    assert!(verify(&correct.join("final.mp4"), None).is_err());
    verify(&correct.join("preview.mp4"), None)?;
    let silent = engine.videos(&root, &source, Some(&Choice::Silent {}), None)?;
    verify(&root.join("final.mp4"), None)?;
    assert!(!silent["final.mp4"].is_empty());
    assert!(make(0, 6).is_err());
    assert!(make(440, 1).is_err());
    Ok(())
}
