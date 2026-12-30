// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Everything the interface says, in short plain Japanese, and how numbers are written.

use super::actions::PowerAction;
use super::choices::Setting;
use super::export::Working;
use super::playlist::Repeat;
use super::refusals::Refusal;
use super::scene::{LABEL, Span, VALUE};
use crate::core::{Lack, Snapshot, Stage, Track};
use crate::export::Codec;
use crate::place::Place;
use crate::program::{self, NAME};
use crate::time::SECOND;
use koma_kit::web_video::is_media;

pub const SMOOTH: &str = "補間";
pub const UPSCALE: &str = "超解像";
pub const NEURAL: &str = "DLSS 5";
pub const COMPARE: &str = "比較";

pub const SMOOTH_LEVELS: [&str; 4] = ["切", "軽い", "標準", "高画質"];
pub const NEURAL_LEVELS: [&str; 4] = ["切", "弱め", "標準", "強め"];
pub const COMPARE_LEVELS: [&str; 3] = ["切", "左右で比べる", "元の映像"];

pub const SPLIT_LEFT: &str = "元";
pub const SPLIT_RIGHT: &str = "処理後";

pub const SIZE: &str = "大きさ";
pub const RATE: &str = "コマ数";
pub const FORMAT: &str = "形式";
/// Who comes first on the graphics card.
pub const FIRST: &str = "優先";
pub const OTHERS_FIRST: &str = "ほかの作業";
pub const EXPORT_FIRST: &str = "書き出し";
pub const KEEP: &str = "元のまま";
pub const EXPORT: &str = "書き出す";
pub const STOP: &str = "やめる";

pub const EMPTY_TITLE: &str = "動画をここにドロップ";
pub const EMPTY_HINT: &str = "Ctrl+O で開く";
pub const LAST_LIST: &str = "前のリスト";
pub const LIST: &str = "再生リスト";
pub const EMPTY_LIST: &str = "ここにドロップすると足せます";
/// Before a time that is typed.
pub const TIME: &str = "時刻";
pub const WAITING: &str = "読み込み中";
/// Subtitles in the type of the interface.
pub const USUAL_FONT: &str = "いつもの書体";

fn value(text: impl Into<String>) -> Span {
    Span::new(text, VALUE)
}

fn label(text: impl Into<String>) -> Span {
    Span::new(text, LABEL)
}

/// What a setting is now: its name, then its value.
pub fn setting(name: &str, now: &str) -> Vec<Span> {
    vec![label(format!("{name}  ")), value(now)]
}

/// The languages one can prefer, and how files write them. The first one stands for no wish.
const LANGUAGES: [(&str, &[&str]); 11] = [
    ("動画のまま", &[]),
    ("日本語", &["ja", "jpn", "jp", "japanese", "日本語"]),
    ("英語", &["en", "eng", "english"]),
    ("中国語", &["zh", "zho", "chi", "chs", "cht"]),
    ("韓国語", &["ko", "kor"]),
    ("フランス語", &["fr", "fra", "fre"]),
    ("ドイツ語", &["de", "deu", "ger"]),
    ("スペイン語", &["es", "spa"]),
    ("イタリア語", &["it", "ita"]),
    ("ポルトガル語", &["pt", "por"]),
    ("ロシア語", &["ru", "rus"]),
];

/// The same as values of a setting.
pub const LANGUAGE_WORDS: [(i32, &str); LANGUAGES.len()] = {
    let mut words = [(0, ""); LANGUAGES.len()];
    let mut index = 0;
    while index < words.len() {
        words[index] = (index as i32, LANGUAGES[index].0);
        index += 1;
    }
    words
};

/// The number of a language in the settings, from what a file says: `jpn`, `ja-JP`, `EN`.
pub fn language(code: &str) -> Option<i32> {
    let code = code.to_lowercase();
    let main = code.split(['-', '_']).next().unwrap_or_default();
    LANGUAGES.iter().position(|(_, codes)| codes.contains(&main)).map(|index| index as i32)
}

/// What tells a track apart from the others: its language and title, or at least its format.
pub fn track(track: &Track) -> String {
    let language = match language(&track.language) {
        Some(known) => LANGUAGES[known as usize].0,
        None if track.language.eq_ignore_ascii_case("und") => "",
        None => &track.language,
    };
    let parts: Vec<&str> = [language, &track.title].into_iter().filter(|part| !part.is_empty()).collect();
    if parts.is_empty() { track.codec.clone() } else { parts.join("  ") }
}

pub fn percent(value: i32) -> String {
    format!("{value} %")
}

/// A language by its name, or as the file writes it.
pub fn language_name(code: &str) -> String {
    language(code).map_or_else(|| code.to_string(), |known| LANGUAGES[known as usize].0.to_string())
}

pub fn repeat(repeat: Repeat) -> &'static str {
    match repeat {
        Repeat::No => "しない",
        Repeat::Film => "この動画",
        Repeat::List => "リスト全体",
    }
}

pub fn power(action: PowerAction) -> &'static str {
    match action {
        PowerAction::Sleep => "スリープ",
        PowerAction::Hibernate => "休止状態",
        PowerAction::ShutDown => "シャットダウン",
        PowerAction::SignOut => "サインアウト",
        PowerAction::Lock => "画面をロック",
        PowerAction::MonitorOff => "モニターを消す",
    }
}

/// `30秒後にシャットダウンします`
pub fn power_soon(action: PowerAction, seconds: i64) -> String {
    let what = match action {
        PowerAction::Sleep => "スリープします",
        PowerAction::Hibernate => "休止状態にします",
        PowerAction::ShutDown => "シャットダウンします",
        PowerAction::SignOut => "サインアウトします",
        PowerAction::Lock => "画面をロックします",
        PowerAction::MonitorOff => "モニターを消します",
    };
    format!("{seconds}秒後に{what}")
}

pub fn films(count: usize) -> String {
    format!("{}本", grouped(count as u64))
}

/// The name of a chapter, or its number when it has none.
pub fn chapter(index: usize, title: &str) -> String {
    if title.is_empty() { format!("チャプター {}", index + 1) } else { title.to_string() }
}

/// `+50 ms`, `0 ms`, `−1,200 ms`
pub fn delay(ms: i32) -> String {
    let sign = match ms {
        0 => "",
        1.. => "+",
        _ => "−",
    };
    format!("{sign}{} ms", grouped(ms.unsigned_abs() as u64))
}

/// `→ 0:01:30.000   2,158コマ目`
pub fn typed_time(ns: i64, source_mhz: u32) -> String {
    let ms = ns / 1_000_000;
    let (h, m, s) = (ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60);
    let time = format!("→ {h}:{m:02}:{s:02}.{:03}", ms % 1000);
    if source_mhz == 0 {
        return time;
    }
    let picture = (ns as f64 * source_mhz as f64 / 1e12).round() as u64;
    format!("{time}   {}コマ目", grouped(picture))
}

/// A long name without its middle, so that its beginning and its extension stay.
pub fn shortened(name: &str, longest: usize) -> String {
    let count = name.chars().count();
    if count <= longest {
        return name.to_string();
    }
    let (first, last) = ((longest - 1) * 2 / 3, (longest - 1) - (longest - 1) * 2 / 3);
    let head: String = name.chars().take(first).collect();
    let tail: String = name.chars().skip(count - last).collect();
    format!("{}…{}", head.trim_end(), tail.trim_start())
}

/// `174 MB`, `1.42 GB`
pub fn bytes(bytes: f64) -> String {
    let (size, unit) =
        if bytes >= 1e9 * 1.073 { (bytes / 1_073_741_824.0, "GB") } else { (bytes / 1_048_576.0, "MB") };
    let digits = if size >= 100.0 { 0 } else { 2 };
    format!("{} {unit}", trimmed(size, digits))
}

/// `10.8 Mbps`, `192 kbps`
pub fn bits(bits: f64) -> String {
    if bits >= 1e6 { format!("{} Mbps", trimmed(bits / 1e6, 1)) } else { format!("{:.0} kbps", bits / 1e3) }
}

pub fn on_off(on: bool) -> &'static str {
    if on { "入" } else { "切" }
}

pub fn notice(text: impl Into<String>) -> Vec<Span> {
    vec![value(text)]
}

/// `0:42`, or `1:02:03` when the video lasts an hour or longer.
pub fn clock(ns: i64, duration_ns: i64) -> String {
    let seconds = ns.max(0) / SECOND;
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if h > 0 || duration_ns >= 3600 * SECOND { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// `0:42 / 2:15`, or only the position while the duration is unknown.
pub fn position(ns: i64, duration_ns: i64) -> Vec<Span> {
    let mut spans = vec![value(clock(ns, duration_ns))];
    if duration_ns > 0 {
        spans.push(label(format!(" / {}", clock(duration_ns, duration_ns))));
    }
    spans
}

/// The usual name of a picture size, by its short side.
pub fn size(short_side: u32) -> &'static str {
    if short_side == 1440 { "1440p" } else { "4K" }
}

pub fn codec(codec: Codec) -> &'static str {
    match codec {
        Codec::H264 => "H.264",
        Codec::Hevc => "HEVC",
        Codec::Av1 => "AV1",
    }
}

const CODECS: [(&str, &str); 20] = [
    ("h264", "H.264"),
    ("hevc", "HEVC (H.265)"),
    ("av1", "AV1"),
    ("vp9", "VP9"),
    ("vp8", "VP8"),
    ("mpeg2video", "MPEG-2"),
    ("mpeg4", "MPEG-4"),
    ("prores", "ProRes"),
    ("aac", "AAC"),
    ("ac3", "Dolby Digital"),
    ("eac3", "Dolby Digital Plus"),
    ("truehd", "Dolby TrueHD"),
    ("dts", "DTS"),
    ("mp3", "MP3"),
    ("flac", "FLAC"),
    ("opus", "Opus"),
    ("vorbis", "Vorbis"),
    ("subrip", "SubRip"),
    ("ass", "ASS"),
    ("hdmv_pgs_subtitle", "PGS（画像の字幕）"),
];

/// What everybody calls the format that FFmpeg calls `name`.
pub fn codec_name(name: &str) -> &str {
    CODECS.iter().find(|(known, _)| *known == name).map_or(name, |(_, usual)| usual)
}

/// Pictures per second.
pub fn rate(mhz: u32) -> String {
    trimmed(mhz as f64 / 1000.0, 3)
}

/// `書き出し 42 %  残り 1:20`
pub fn working(working: &Working) -> Vec<Span> {
    let name = label("書き出し ");
    if working.stopping {
        return vec![name, value("やめています")];
    }
    let Some(permille) = working.permille else { return vec![name, value("準備中")] };
    let mut spans = vec![name, value(format!("{} %", permille / 10))];
    if let Some(seconds) = working.seconds_left.filter(|seconds| *seconds > 0) {
        spans.push(label("  残り "));
        spans.push(value(clock(seconds as i64 * SECOND, 0)));
    }
    spans
}

/// Megabytes of a million bytes, as downloads are counted.
pub fn megabytes(bytes: u64) -> String {
    grouped(bytes.div_ceil(1_000_000))
}

/// `312 / 622 MB`
pub fn parts_progress(done: u64, of: u64) -> String {
    format!("{} / {} MB", megabytes(done), megabytes(of))
}

pub const NO_RUNTIME_YET: &str =
    "ランタイムがまだ見つからないので、インストールが終わってから「使う」を押してください。";

/// The line about NVIDIA's libraries while they are being loaded.
pub fn parts_working(done: u64, of: u64) -> Vec<Span> {
    setting("NVIDIAの部品", &parts_progress(done, of))
}

/// Why NVIDIA's libraries have not come, and what to do, in one sentence. `reason` comes from the kit.
pub fn parts_failure(reason: &str) -> String {
    let says = |words: &[&str]| words.iter().any(|word| reason.contains(word));
    if let Some((needed, _)) = reason.split_once(" MB are needed on the disk") {
        return format!("ディスクの空きが{needed} MB必要なので、空けてからもう一度試してください。");
    }
    let sentence = if says(&["the disk is full"]) {
        "ディスクがいっぱいなので、空けてからもう一度試してください。"
    } else if says(&["the folder", "the disk says"]) {
        "ディスクに書き込めないので、ディスクとウイルス対策ソフトを確かめてからもう一度試してください。"
    } else if says(&["not the file it should be"]) {
        "届いたファイルが違うものだったので、時間をおいてからもう一度試してください。"
    } else if says(&["no encryption"]) {
        "NVIDIAのサーバーに安全につなげないので、PCの日付と時刻を確かめてからもう一度試してください。"
    } else if says(&["answers 5", "answers 429"]) {
        "NVIDIAのサーバーが混んでいるので、時間をおいてからもう一度試してください。"
    } else if says(&["answers ", "sends ", "may not be asked"]) {
        "NVIDIAのサーバーがファイルを渡さないので、新しい版が出ていないか確かめてください。"
    } else {
        "NVIDIAのサーバーにつながらないので、接続を確かめてからもう一度試してください。"
    };
    sentence.into()
}

/// Why the list does not go to a film by itself.
pub fn elsewhere(server: &str) -> String {
    let server = shortened(server, 40);
    format!("別のコンピューター（{server}）にある動画なので、再生リストで選ぶと接続して開きます。")
}

/// Beside the word that starts an export.
pub const OTHER_SOUND: &str = "足した音声は書き出せないので、動画の音声で書き出します。";

/// Why something does not work here although NVIDIA's libraries are there.
pub fn refused(setting: Setting, why: Refusal, card: &str) -> String {
    let name = match setting {
        Setting::Smooth => SMOOTH,
        Setting::Upscale => UPSCALE,
        _ => NEURAL,
    };
    // Frame generation needs a card of the 40 series.
    let is_older = ["GeForce RTX 2", "GeForce RTX 3"].iter().any(|series| card.contains(series));
    match why {
        Refusal::OldDriver => {
            format!("{name}には新しいドライバーが要るので、NVIDIAのドライバーを更新してください。")
        }
        Refusal::Unknown if setting == Setting::Smooth && is_older => {
            format!("{name}にはRTX 40以降のカードが要るので、このカードでは使えません。")
        }
        Refusal::Card => format!("{name}は、このグラフィックカードでは使えません。"),
        Refusal::Unknown => format!("{name}は、このグラフィックカードかドライバーでは使えません。"),
    }
}

/// Why a film is not in the recycle bin. `why` comes from the kit.
pub fn not_recycled(why: &str, name: &str) -> Vec<Span> {
    if has_no_bin(why) {
        notice("このドライブにはごみ箱がないので、移せませんでした。")
    } else {
        setting("ごみ箱に入れられませんでした", name)
    }
}

/// The drive has no bin, or cannot give a file a second name while Windows works, which exFAT cannot.
pub fn has_no_bin(why: &str) -> bool {
    let no_second_name = why.contains("cannot be kept safe here")
        && ["(os error 1)", "(os error 50)"].iter().any(|code| why.contains(code));
    why.contains("there is no recycle bin") || no_second_name
}

/// What went wrong with an export and what to do, in one sentence. `reason` comes from the export program.
pub fn export_failure(reason: &str) -> String {
    let says = |words: &[&str]| words.iter().any(|word| reason.to_ascii_lowercase().contains(word));
    if let Some((_, file)) = reason.split_once("is now called ") {
        let name = file.rsplit(['\\', '/']).next().unwrap_or(file);
        return format!("書き出しは終わりましたが名前を付けられず、{name} のまま残しました。");
    }
    let sentence = if says(&["no space", "disk full"]) {
        "保存先の空き容量が足りないので、空けてからもう一度書き出してください。"
    } else if says(&["replace the film"]) {
        "元の動画には上書きできないので、別の名前で書き出してください。"
    } else if says(&["in use"]) {
        "同じ名前のファイルが使われているので、閉じるか別の名前で書き出してください。"
    } else if says(&["reading the film"]) {
        "元の動画を途中から読めないので、ファイルかディスクを確かめてください。"
    } else if says(&["new file cannot be written", "permission denied"]) {
        "保存先に書き込めないので、別の場所か名前で書き出してください。"
    } else if says(&["card cannot write av1"]) {
        "このグラフィックカードはAV1で書き出せないので、HEVCかH.264を選んでください。"
    } else if says(&["card cannot write hevc"]) {
        "このグラフィックカードはHEVCで書き出せないので、H.264を選んでください。"
    } else if says(&["card cannot write"]) {
        "このグラフィックカードではこの形式で書き出せないので、別の形式を選んでください。"
    } else if says(&["memory"]) {
        "グラフィックカードのメモリーが足りないので、少し待ってから書き出してください。"
    } else {
        return format!(
            "書き出しが途中で止まったので、もう一度試すか {} で理由を確かめてください。",
            program::log_name()
        );
    };
    sentence.to_string()
}

pub fn continue_from(position_ns: i64) -> String {
    format!("{} から", clock(position_ns, 0))
}

pub fn speed(permille: u32) -> String {
    format!("{}倍", trimmed(permille as f64 / 1000.0, 2))
}

/// A number with at most `digits` decimals and no trailing zeros.
fn trimmed(number: f64, digits: usize) -> String {
    let text = format!("{number:.digits$}");
    if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.').to_string() } else { text }
}

fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// The part of a graphics card's name that tells two cards apart.
fn short_gpu(name: &str) -> String {
    let name = name.replace("(TM)", "").replace("(R)", "");
    let noise = ["NVIDIA", "GeForce", "AMD", "Intel", "Blackwell", "Workstation", "Edition", "Generation"];
    let words: Vec<&str> = name.split_whitespace().filter(|word| !noise.contains(word)).collect();
    words.join(" ")
}

/// The lines of the stats panel. Each one answers a question.
pub fn stats(core: &Snapshot, wanted_level: u32) -> Vec<Vec<Span>> {
    let mut lines = Vec::new();

    let source = rate(core.source_mhz);
    if core.hold_vsyncs == 0 {
        lines.push(vec![value(source), label(" fps   元のコマをそのまま表示")]);
    } else {
        let output = trimmed(core.output_mhz as f64 / 1000.0, 2);
        let hold = if core.hold_vsyncs == 1 { String::new() } else { core.hold_vsyncs.to_string() };
        lines.push(vec![
            value(source),
            label(" → "),
            value(output),
            label(format!(" fps   {hold}リフレッシュごとに1コマ")),
        ]);
    }

    if level_lowered(core, wanted_level) {
        let name = |level: u32| SMOOTH_LEVELS[level.min(3) as usize];
        let (wanted, used) = (name(wanted_level), name(core.smooth_level));
        lines.push(vec![
            label("GPUが混んでいるので補間を下げています   "),
            value(format!("{wanted} → {used}")),
        ]);
    }

    let mut times = Vec::new();
    let mut time = |name: &str, ms: f32| {
        let gap = if times.is_empty() { "" } else { "   " };
        times.push(label(format!("{gap}{name} ")));
        times.push(value(format!("{ms:.1}")));
    };
    time("デコード", core.ms.decode);
    for (stage, name, ms) in [
        (core.neural, NEURAL, core.ms.neural),
        (core.smooth, SMOOTH, core.ms.smooth),
        (core.upscale, UPSCALE, core.ms.upscale),
    ] {
        if stage == Stage::Active {
            time(name, ms);
        }
    }
    time("出力", core.ms.output);
    times.push(label(" ms"));
    lines.push(times);

    lines.push(vec![label("GPUの使用時間 "), value(format!("{:.0}", core.gpu_budget * 100.0)), label(" %")]);
    lines.push(vec![
        label("描きため "),
        value(core.ready_frames.to_string()),
        label(format!(" / {} コマ", core.ready_capacity)),
    ]);
    let mut late = vec![
        label("遅れ "),
        value(grouped(core.late_flips)),
        label(format!(" / {} コマ", grouped(core.flips))),
    ];
    if core.skipped_frames > 0 {
        late.push(label("   飛ばし "));
        late.push(value(grouped(core.skipped_frames)));
    }
    lines.push(late);
    lines.push(vec![
        label("音とのずれ "),
        value(format!("{:+.1}", core.av_error_ns as f64 / 1e6)),
        label(" ms"),
    ]);

    let (work, display) = (short_gpu(&core.work_gpu), short_gpu(&core.display_gpu));
    lines.push(if work == display {
        vec![label("処理と表示 "), value(work)]
    } else {
        vec![label("処理 "), value(work), label("   表示 "), value(display)]
    });
    let is_known = |name: &&str| !name.is_empty() && *name != "unknown";
    let format: Vec<&str> = [codec_name(&core.codec), &core.color].into_iter().filter(is_known).collect();
    lines.push(vec![
        value(format!("{}×{}", core.video.0, core.video.1)),
        label(format!(" {} → ", format.join(" "))),
        value(format!("{}×{}", core.shown.0, core.shown.1)),
    ]);
    lines
}

/// The core works with less than the chosen level because it cannot keep up.
pub fn level_lowered(core: &Snapshot, wanted_level: u32) -> bool {
    core.smooth == Stage::Active && core.smooth_level < wanted_level
}

/// A title that somebody else has written, without its line breaks.
pub fn one_line(text: &str) -> String {
    let words = text.split(|c: char| c.is_whitespace() || c.is_control()).filter(|word| !word.is_empty());
    words.collect::<Vec<_>>().join(" ")
}

/// A name without the signs that no file can have.
pub fn file_name(name: &str) -> String {
    let forbidden = |c: char| c.is_control() || r#"\\/:*?"<>|"#.contains(c);
    name.chars().map(|c| if forbidden(c) { '_' } else { c }).collect()
}

/// What the PC does not have, and what to do.
pub fn lack(lack: Lack) -> &'static str {
    match lack {
        Lack::Card => {
            "NVIDIAのグラフィックカードが見つからないので、GeForce\u{a0}RTX\u{a0}20シリーズ以降のあるPCで開くか、カードがあるならドライバーを入れてください。"
        }
        Lack::NewDriver => "NVIDIAのドライバーが古いので、バージョン580以降にしてから開き直してください。",
        Lack::Processor => "このPCのCPUはAVX2に対応していないので、対応したCPUのあるPCで開いてください。",
        Lack::NewCard => {
            "このグラフィックカードでは動かないので、GeForce\u{a0}RTX\u{a0}20シリーズ以降のあるPCで開いてください。"
        }
    }
}

/// NVIDIA's licence asks for the names of its SDKs and for the mark NVIDIA RTX™, so these words stay as they are.
pub const ABOUT_NVIDIA: &str = "NVIDIA RTX™ の技術を使っています。DLSS 5はNVIDIA NGX SDK、超解像とフレーム生成はNVIDIA Video Effects SDKによるものです。\nNVIDIAはこのソフトを後援も推奨もしていません。NVIDIA、GeForce、RTX、DLSSはNVIDIA Corporationの商標です。";
pub const DRIVERS: &str = "NVIDIAのドライバーのページを開く";
pub const NO_PICTURES: &str =
    "映像の準備ができないので、グラフィックドライバーを確かめてから開き直してください。";

/// Something that was delivered with the program cannot be found or used.
pub fn part_is_missing(file: &str) -> String {
    format!("{file} を使えないので、{NAME} のzipをもう一度まるごと展開してください。")
}

/// One sentence with what happened and what to do. A core message in Japanese says it better itself. With `web_helper`
/// the pages of video sites can be opened.
pub fn open_failure(place: &Place, exists: bool, web_helper: bool, core_message: &str) -> (String, String) {
    let name = place.name();
    if !exists {
        let text = format!("{name} が見つからないので、場所や名前が変わっていないか確かめてください。");
        return (text, String::new());
    }
    if core_message.chars().any(|c| c as u32 >= 0x3000) {
        return (core_message.to_string(), String::new());
    }
    // It is not about the film, and only a new start helps.
    if core_message.starts_with("the way to the monitor is lost") {
        return (
            format!("画面に出せなくなったので、{NAME} を開き直してください。"),
            core_message.to_string(),
        );
    }
    let text = match place {
        Place::File(_) => format!("{name} を開けないので、ファイルが壊れていないか確かめてください。"),
        Place::Web(address) if !web_helper && !is_media(address) => {
            format!("このページの動画を開くには、yt-dlp.exeを{}の隣に置いてください。", program::file_name())
        }
        Place::Web(_) => format!("{name} を開けないので、アドレスと接続を確かめてください。"),
    };
    (text, core_message.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::StageTimes;

    fn plain(spans: &[Span]) -> String {
        spans.iter().map(|span| span.text.as_str()).collect()
    }

    #[test]
    fn times() {
        assert_eq!(clock(42 * SECOND + 999_000_000, 135 * SECOND), "0:42");
        assert_eq!(clock(754 * SECOND, 3599 * SECOND), "12:34");
        assert_eq!(clock(42 * SECOND, 3600 * SECOND), "0:00:42");
        assert_eq!(clock(3723 * SECOND, 0), "1:02:03");
        assert_eq!(plain(&position(42 * SECOND, 135 * SECOND)), "0:42 / 2:15");
        assert_eq!(plain(&position(42 * SECOND, 0)), "0:42");
    }

    #[test]
    fn numbers() {
        assert_eq!([speed(1000), speed(1250), speed(500)], ["1倍", "1.25倍", "0.5倍"]);
        assert_eq!(
            [grouped(0), grouped(999), grouped(8412), grouped(1234567)],
            ["0", "999", "8,412", "1,234,567"]
        );
    }

    #[test]
    fn numbers_with_units() {
        assert_eq!([delay(50), delay(0), delay(-1200)], ["+50 ms", "0 ms", "−1,200 ms"]);
        assert_eq!([bytes(182_452_224.0), bytes(1.5e9), bytes(3.2e6)], ["174 MB", "1.4 GB", "3.05 MB"]);
        assert_eq!([bits(10_811_983.0), bits(192_000.0)], ["10.8 Mbps", "192 kbps"]);
        assert_eq!(typed_time(90 * SECOND, 23_976), "→ 0:01:30.000   2,158コマ目");
        assert_eq!(typed_time(3_723_500_000_000, 0), "→ 1:02:03.500");
    }

    #[test]
    fn a_long_name_keeps_its_beginning_and_its_end() {
        assert_eq!(shortened("夏.mkv", 10), "夏.mkv");
        let long = shortened("とても長い名前の動画の、とても長い名前.mkv", 16);
        assert_eq!(long, "とても長い名前の動画…前.mkv");
        assert_eq!(long.chars().count(), 16);
    }

    #[test]
    fn languages_have_many_spellings() {
        assert_eq!(
            [language("jpn"), language("JA-JP"), language("en"), language("xx")],
            [Some(1), Some(1), Some(2), None]
        );
        assert_eq!([language_name("ger"), language_name("tlh")], ["ドイツ語", "tlh"]);
    }

    #[test]
    fn stats_read_like_the_specification() {
        let core = Snapshot {
            video: (1920, 1080),
            shown: (2560, 1440),
            source_mhz: 23_976,
            output_mhz: 119_993,
            hold_vsyncs: 3,
            smooth: Stage::Active,
            upscale: Stage::Active,
            smooth_level: 2,
            ms: StageTimes { decode: 0.6, smooth: 2.6, upscale: 1.1, neural: 0.0, output: 0.2 },
            gpu_budget: 0.312,
            ready_frames: 28,
            ready_capacity: 32,
            flips: 8412,
            av_error_ns: 400_000,
            codec: "h264".into(),
            color: "bt709".into(),
            display_gpu: "NVIDIA GeForce RTX 5070".into(),
            work_gpu: "NVIDIA RTX 6000 Ada Generation".into(),
            ..Snapshot::default()
        };
        let lines: Vec<String> = stats(&core, 2).iter().map(|line| plain(line)).collect();
        assert_eq!(
            lines,
            [
                "23.976 → 119.99 fps   3リフレッシュごとに1コマ",
                "デコード 0.6   補間 2.6   超解像 1.1   出力 0.2 ms",
                "GPUの使用時間 31 %",
                "描きため 28 / 32 コマ",
                "遅れ 0 / 8,412 コマ",
                "音とのずれ +0.4 ms",
                "処理 RTX 6000 Ada   表示 RTX 5070",
                "1920×1080 H.264 bt709 → 2560×1440",
            ]
        );
        let neural =
            Snapshot { neural: Stage::Active, ms: StageTimes { neural: 4.2, ..core.ms }, ..core.clone() };
        let times = plain(&stats(&neural, 2)[1]);
        assert_eq!(times, "デコード 0.6   DLSS 5 4.2   補間 2.6   超解像 1.1   出力 0.2 ms");
        let lowered = Snapshot { smooth_level: 1, ..core };
        assert!(plain(&stats(&lowered, 2)[1]).ends_with("標準 → 軽い"));
    }

    #[test]
    fn titles_of_others_stand_on_one_line() {
        assert_eq!(one_line(" 夏「祭り」\r\n\tback  again\u{0}"), "夏「祭り」 back again");
    }

    #[test]
    fn a_failure_is_one_sentence_and_keeps_the_technical_message_apart() {
        let open_failure = |text: &str, exists: bool, helper: bool, message: &str| {
            open_failure(&Place::read(text).unwrap(), exists, helper, message)
        };
        let (text, detail) = open_failure("夏.mkv", true, false, "moov atom not found");
        assert_eq!(text.matches('。').count(), 1);
        assert_eq!(detail, "moov atom not found");
        let japanese = "この形式の音声には対応していません。";
        assert_eq!(open_failure("夏.mkv", true, false, japanese), (japanese.to_string(), String::new()));
        assert!(open_failure("夏.mkv", false, false, "ENOENT").0.contains("見つからない"));
        let page = "https://example.org/watch?v=1";
        assert!(open_failure(page, true, false, "404").0.contains("yt-dlp"), "what is missing");
        assert!(open_failure(page, true, true, "404").0.contains("アドレス"));
        assert!(open_failure("https://example.org/a.mp4", true, false, "404").0.contains("アドレス"));
        assert!(
            open_failure("夏.mkv", true, false, "the way to the monitor is lost: 0x887a0005")
                .0
                .contains("開き直して")
        );
    }

    /// The reasons are those of `main_koma_export.cpp`.
    #[test]
    fn a_failed_export_says_what_to_do() {
        let log = program::log_name();
        for (reason, says) in [
            ("write: No space left on device", "空き容量"),
            ("the new file would replace the film", "上書きできない"),
            ("the file is in use, so it cannot be replaced: D:\\a.mp4", "使われている"),
            ("reading the film: Permission denied", "読めない"),
            ("the new file cannot be written (5): D:\\a.mp4.part", "保存先に書き込めない"),
            ("CUDA_ERROR_OUT_OF_MEMORY in cuMemAllocPitch", "メモリー"),
            ("this card cannot write av1", "AV1で書き出せないので、HEVCかH.264"),
            ("this card cannot write hevc", "HEVCで書き出せないので、H.264"),
            ("something else", &log),
        ] {
            let sentence = export_failure(reason);
            assert!(sentence.contains(says) && sentence.matches('。').count() == 1, "{reason}: {sentence}");
        }
        let kept = export_failure(
            "the finished file could not get its name (32) and is now called D:\\動画\\夏.mp4.part",
        );
        assert_eq!(kept, "書き出しは終わりましたが名前を付けられず、夏.mp4.part のまま残しました。");
    }

    #[test]
    fn what_a_card_does_not_offer_is_said_without_guessing() {
        let older = "NVIDIA GeForce RTX 3060";
        let says = |setting, why, card| refused(setting, why, card);
        assert!(says(Setting::Smooth, Refusal::Unknown, older).contains("RTX 40以降"));
        assert!(!says(Setting::Smooth, Refusal::Unknown, "NVIDIA GeForce RTX 5070").contains("40"));
        assert!(!says(Setting::Upscale, Refusal::Unknown, older).contains("40"));
        assert!(says(Setting::Neural, Refusal::OldDriver, older).starts_with("DLSS 5には新しいドライバー"));
    }

    /// The reasons are those of `koma_kit::recycle`.
    #[test]
    fn a_drive_without_a_bin_is_told_from_other_reasons() {
        let says = |why: &str| not_recycled(why, "夏.mkv").iter().map(|span| &*span.text).collect::<String>();
        for why in [
            "there is no recycle bin for it (0x80004004)",
            "it cannot be kept safe here: Incorrect function. (os error 1) (0x80004004)",
        ] {
            assert_eq!(says(why), "このドライブにはごみ箱がないので、移せませんでした。");
        }
        for why in [
            "it cannot be kept safe here: Access is denied. (os error 5) (0x80004004)",
            "it does not fit into the recycle bin (0x80004004)",
        ] {
            assert!(says(why).contains("夏.mkv"));
        }
    }

    /// The reasons are those of `koma_kit::parts`.
    #[test]
    fn libraries_that_have_not_come_say_what_to_do() {
        for (reason, says) in [
            ("1291 MB are needed on the disk, and 300 MB are free", "1291 MB"),
            ("nvngx_dlssnr.dll: the disk is full", "いっぱい"),
            ("nvngx_dlssnr.dll: the disk says: Access is denied. (os error 5)", "書き込めない"),
            ("the folder cannot be made: Access is denied. (os error 5)", "書き込めない"),
            ("nppc64_12.dll: this is not the file it should be", "違うもの"),
            ("nppc64_12.dll: pypi.nvidia.com cannot be found", "接続"),
            ("nppc64_12.dll: the way to github.com fails with error 12030", "接続"),
            ("nppc64_12.dll: github.com has no encryption that Windows trusts", "日付と時刻"),
            ("nppc64_12.dll: github.com answers 503", "混んでいる"),
            ("nppc64_12.dll: pypi.nvidia.com answers 404", "新しい版"),
            ("nppc64_12.dll: pypi.nvidia.com sends only whole files", "新しい版"),
        ] {
            let sentence = parts_failure(reason);
            assert!(sentence.contains(says) && sentence.matches('。').count() == 1, "{reason}: {sentence}");
        }
    }
}
