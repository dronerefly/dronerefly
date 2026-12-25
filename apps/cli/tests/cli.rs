//! The commands as people run them, on the logs of the fixtures

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures");

/// A folder of its own for a test, with these logs of the fixtures in it
fn folder(test: &str, logs: &[&str]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dronerefly-cli-{test}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    for log in logs {
        fs::copy(Path::new(FIXTURES).join(log), dir.join(log)).unwrap();
    }
    dir
}

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_dronerefly"))
        .args(args)
        .env_remove("DJI_API_KEY")
        .output()
        .unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn a_log_is_converted_beside_itself_to_each_format_asked() {
    let dir = folder("beside", &["v11_spark.txt"]);
    let log = dir.join("v11_spark.txt");
    let out = run(&["convert", "--to", "refly,gpx,csv", log.to_str().unwrap()]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    // The files written, a line each
    assert_eq!(text(&out.stdout).lines().count(), 3);
    assert!(fs::read(dir.join("v11_spark.refly"))
        .unwrap()
        .starts_with(b"PAR1"));
    assert!(text(&fs::read(dir.join("v11_spark.gpx")).unwrap()).contains("<trkpt"));
    assert!(text(&fs::read(dir.join("v11_spark.csv")).unwrap()).starts_with("time_s,"));
}

#[test]
fn a_flight_file_converts_again_but_never_over_itself() {
    let dir = folder("again", &["v11_spark.txt"]);
    let log = dir.join("v11_spark.txt");
    assert!(run(&["convert", log.to_str().unwrap()]).status.success());
    let refly = dir.join("v11_spark.refly");
    let out = run(&["convert", "-t", "kml", refly.to_str().unwrap()]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(dir.join("v11_spark.kml").exists());

    let out = run(&["convert", refly.to_str().unwrap()]);
    assert!(!out.status.success());
    assert!(text(&out.stderr).contains("written over it"));
}

#[test]
fn several_logs_go_to_a_folder_and_one_that_fails_leaves_the_others() {
    let dir = folder("folder", &["v11_spark.txt", "v8.txt"]);
    let out_dir = dir.join("out");
    let missing = dir.join("missing.txt");
    let logs = [dir.join("v11_spark.txt"), missing, dir.join("v8.txt")];
    let mut args = vec!["convert", "-o", out_dir.to_str().unwrap()];
    args.extend(logs.iter().map(|log| log.to_str().unwrap()));
    let out = run(&args);
    assert!(!out.status.success());
    assert!(text(&out.stderr).contains("missing.txt: can't be read"));
    assert!(out_dir.join("v11_spark.refly").exists() && out_dir.join("v8.refly").exists());
}

#[test]
fn one_file_goes_to_the_standard_output() {
    let dir = folder("stdout", &["v11_spark.txt"]);
    let log = dir.join("v11_spark.txt");
    let out = run(&[
        "convert",
        "-t",
        "csv",
        "--channels",
        "latitude,longitude",
        "--rate",
        "1",
        "-o",
        "-",
        log.to_str().unwrap(),
    ]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let csv = text(&out.stdout);
    assert_eq!(
        csv.lines().next(),
        Some("time_s,date_time,latitude_deg,longitude_deg")
    );
    // A row a second
    assert!(
        (300..=310).contains(&csv.lines().count()),
        "{}",
        csv.lines().count()
    );

    // Any other rate: one every ten seconds
    let rows = |rate| {
        run(&[
            "convert",
            "-tcsv",
            "--rate",
            rate,
            "-o-",
            log.to_str().unwrap(),
        ])
    };
    assert_eq!(text(&rows("0.1").stdout).lines().count(), 32);
    assert!(!rows("0").status.success());

    // A part of the flight, its times those of the whole
    let part = |start, end| {
        let span = ["--start", start, "--end", end];
        run(&[
            &["convert", "-tcsv", "--rate=1", "-o-", log.to_str().unwrap()][..],
            &span,
        ]
        .concat())
    };
    let csv = text(&part("60", "62").stdout).to_owned();
    let times: Vec<_> = csv
        .lines()
        .skip(1)
        .filter_map(|row| row.split(',').next())
        .collect();
    assert_eq!(times, ["60.000", "61.000", "62.000"]);
    assert!(!part("62", "60").status.success());

    let out = run(&["convert", "-t", "gpx,kml", "-o", "-", log.to_str().unwrap()]);
    assert!(!out.status.success());
}

#[test]
fn info_gives_the_same_json_as_the_package() {
    let dir = folder("info", &["v11_spark.txt"]);
    let log = dir.join("v11_spark.txt");
    let out = run(&["info", "--json", log.to_str().unwrap()]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["meta"]["aircraft"]["model"], "Spark");
    assert_eq!(json["meta"]["format"], "dji");
    assert_eq!(json["meta"]["formatName"], "DJI flight record");
    assert!(json["summary"]["maxHorizontalSpeed"].is_number());

    let out = run(&["info", log.to_str().unwrap()]);
    let info = text(&out.stdout);
    assert!(
        info.contains("DJI Spark") && info.contains("Duration  5:04"),
        "{info}"
    );
}

#[test]
fn the_images_of_a_log_are_written_with_their_date_and_place() {
    let dir = folder("images", &["v8.txt", "v9_inspire1.txt", "v11_spark.txt"]);
    let path = |name: &str| dir.join(name).to_str().unwrap().to_owned();
    let out = run(&["images", &path("v8.txt")]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let names = ["00-06-01", "00-07-35", "00-11-13", "00-13-54"];
    let files = names.map(|name| path(&format!("v8_{name}.jpg")));
    assert_eq!(text(&out.stdout).lines().collect::<Vec<_>>(), files);
    let has = |file: &str, text: &[u8]| {
        let file = fs::read(file).unwrap();
        assert!(file.starts_with(&[0xff, 0xd8]));
        file.windows(text.len()).any(|bytes| bytes == text)
    };
    assert!(has(&files[0], b"2016:12:03 16:05:"));
    assert!(has(&files[0], b"WGS-84"));

    // As the log holds them, in a folder
    let to = path("out");
    let out = run(&["images", "--no-exif", "-o", &to, &path("v8.txt")]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(!has(&path("out/v8_00-06-01.jpg"), b"WGS-84"));

    // One whose time isn't known has no date, and a log without any isn't a failure
    let logs = [path("v9_inspire1.txt"), path("v11_spark.txt")];
    let out = run(&["images", &logs[0], &logs[1]]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(text(&out.stderr).contains("v11_spark.txt: no images"));
    assert_eq!(text(&out.stdout).lines().count(), 1);
    assert!(!has(&path("v9_inspire1_unknown-time-1.jpg"), b"2018:"));

    let info = run(&["info", &path("v8.txt")]);
    assert!(text(&info.stdout).contains("4 images in the log"));
}

#[test]
fn an_encrypted_log_is_read_with_the_keys_kept_for_it() {
    let dir = folder("keys", &["v14_mini4pro.txt"]);
    let log = dir.join("v14_mini4pro.txt");
    let out = run(&["info", log.to_str().unwrap()]);
    assert!(!out.status.success());
    assert!(text(&out.stderr).contains("--dji-api-key"));

    let keys = dir.join("keys");
    fs::create_dir_all(&keys).unwrap();
    let bytes = fs::read(&log).unwrap();
    let id = dronerefly_flight_log::sha256(&bytes);
    let kept = Path::new(FIXTURES).join("v14_mini4pro.keychains.json");
    fs::copy(kept, keys.join(format!("{id}.json"))).unwrap();
    let out = run(&[
        "info",
        "--keychains",
        keys.to_str().unwrap(),
        log.to_str().unwrap(),
    ]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(text(&out.stdout).contains("Mini 4 Pro"));
}

#[test]
fn a_compact_flight_file_is_smaller_and_info_tells_it() {
    let dir = folder("compact", &["v11_spark.txt"]);
    let log = dir.join("v11_spark.txt");
    let (exact, compact) = (dir.join("exact.refly"), dir.join("compact.refly"));
    let convert = |file: &Path, options: &[&str]| {
        let files = [log.to_str().unwrap(), "-o", file.to_str().unwrap()];
        let out = run(&[&["convert"], options, &files[..]].concat());
        assert!(out.status.success(), "{}", text(&out.stderr));
    };
    convert(&exact, &[]);
    convert(&compact, &["--compact"]);
    let size = |file: &Path| fs::metadata(file).unwrap().len();
    assert!(size(&compact) < size(&exact));

    let info = |file: &Path| text(&run(&["info", file.to_str().unwrap()]).stdout);
    assert!(info(&compact).contains("rounded"));
    assert!(!info(&exact).contains("rounded"));
}
