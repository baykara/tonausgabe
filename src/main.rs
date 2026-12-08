//! tonausgabe — read, switch and safely restore the default sound output of a Mac.
//!
//! No sudo, no third-party crates: CoreAudio directly (AudioObjectGet/SetPropertyData). Only the default output is
//! changed, never the output for system sounds and never an input.
//!
//!   tonausgabe liste                      all output devices as JSON
//!   tonausgabe jetzt                      current default output as JSON
//!   tonausgabe setze <UID|Name>           set default output (exact UID, else exact name, else name contains)
//!   tonausgabe zurueck <UID>              back to UID; if the device is gone: best real device (headphones before speakers)
//!   tonausgabe echt                       best real (non-virtual) output device as JSON
//!   tonausgabe wache --zurueck <UID> --nur-wenn <UID> --puls <file> [--frist 20] [--max 21600]
//!        Watchdog (runs detached): as long as <file> exists and is younger than --frist seconds, do nothing. Otherwise
//!        (or after --max seconds) switch back, but only if the output is still on --nur-wenn (if somebody changed it
//!        by hand, it stays). Then it exits. This way the Mac never stays stuck on a virtual device such as BlackHole
//!        when the program that switched the output crashes.
use std::ffi::{c_char, c_void, CStr};
use std::time::{Duration, Instant, SystemTime};

type OSStatus = i32;
type AudioObjectID = u32;

#[repr(C)]
struct Adresse {
    selector: u32,
    scope: u32,
    element: u32,
}

#[link(name = "CoreAudio", kind = "framework")]
extern "C" {
    fn AudioObjectGetPropertyDataSize(id: AudioObjectID, a: *const Adresse, qs: u32, q: *const c_void, gr: *mut u32) -> OSStatus;
    fn AudioObjectGetPropertyData(id: AudioObjectID, a: *const Adresse, qs: u32, q: *const c_void, gr: *mut u32, d: *mut c_void) -> OSStatus;
    fn AudioObjectSetPropertyData(id: AudioObjectID, a: *const Adresse, qs: u32, q: *const c_void, gr: u32, d: *const c_void) -> OSStatus;
}
#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFStringGetCString(s: *const c_void, buf: *mut c_char, groesse: isize, kodierung: u32) -> u8;
    fn CFRelease(p: *const c_void);
}

const fn cc(s: &[u8; 4]) -> u32 {
    ((s[0] as u32) << 24) | ((s[1] as u32) << 16) | ((s[2] as u32) << 8) | (s[3] as u32)
}
const SYSTEM: AudioObjectID = 1;
const GERAETE: u32 = cc(b"dev#");
const STANDARD_AUS: u32 = cc(b"dOut");
const GLOBAL: u32 = cc(b"glob");
const AUSGABE: u32 = cc(b"outp");
const STROEME: u32 = cc(b"stm#");
const NAME: u32 = cc(b"lnam");
const UID: u32 = cc(b"uid ");
const TRANSPORT: u32 = cc(b"tran");
const UTF8: u32 = 0x0800_0100;

#[derive(Clone)]
struct Geraet {
    id: AudioObjectID,
    uid: String,
    name: String,
    transport: String,
}

fn adr(selector: u32, scope: u32) -> Adresse {
    Adresse { selector, scope, element: 0 }
}

fn u32_lesen(id: AudioObjectID, selector: u32) -> Option<u32> {
    let a = adr(selector, GLOBAL);
    let mut wert: u32 = 0;
    let mut gr = 4u32;
    let st = unsafe { AudioObjectGetPropertyData(id, &a, 0, std::ptr::null(), &mut gr, &mut wert as *mut u32 as *mut c_void) };
    (st == 0).then_some(wert)
}

fn text_lesen(id: AudioObjectID, selector: u32) -> String {
    let a = adr(selector, GLOBAL);
    let mut s: *const c_void = std::ptr::null();
    let mut gr = std::mem::size_of::<*const c_void>() as u32;
    let st = unsafe { AudioObjectGetPropertyData(id, &a, 0, std::ptr::null(), &mut gr, &mut s as *mut _ as *mut c_void) };
    if st != 0 || s.is_null() {
        return String::new();
    }
    let mut buf = vec![0 as c_char; 1024];
    let ok = unsafe { CFStringGetCString(s, buf.as_mut_ptr(), buf.len() as isize, UTF8) };
    unsafe { CFRelease(s) };
    if ok == 0 {
        return String::new();
    }
    unsafe { CStr::from_ptr(buf.as_ptr()) }.to_string_lossy().into_owned()
}

fn hat_ausgabe(id: AudioObjectID) -> bool {
    let a = adr(STROEME, AUSGABE);
    let mut gr = 0u32;
    let st = unsafe { AudioObjectGetPropertyDataSize(id, &a, 0, std::ptr::null(), &mut gr) };
    st == 0 && gr > 0
}

fn transport_name(t: u32) -> String {
    match &t.to_be_bytes() {
        b"bltn" => "eingebaut".into(),
        b"virt" => "virtuell".into(),
        b"blue" | b"blea" => "bluetooth".into(),
        b"usb " => "usb".into(),
        b"hdmi" | b"dprt" => "bildschirm".into(),
        b"airp" => "airplay".into(),
        b"cont" => "continuity".into(),
        b"aggr" => "aggregat".into(),
        _ => "andere".into(),
    }
}

fn geraet(id: AudioObjectID) -> Geraet {
    Geraet { id, uid: text_lesen(id, UID), name: text_lesen(id, NAME), transport: transport_name(u32_lesen(id, TRANSPORT).unwrap_or(0)) }
}

fn ausgaben() -> Vec<Geraet> {
    let a = adr(GERAETE, GLOBAL);
    let mut gr = 0u32;
    if unsafe { AudioObjectGetPropertyDataSize(SYSTEM, &a, 0, std::ptr::null(), &mut gr) } != 0 {
        return vec![];
    }
    let mut ids = vec![0u32; gr as usize / 4];
    if unsafe { AudioObjectGetPropertyData(SYSTEM, &a, 0, std::ptr::null(), &mut gr, ids.as_mut_ptr() as *mut c_void) } != 0 {
        return vec![];
    }
    ids.into_iter().filter(|&i| hat_ausgabe(i)).map(geraet).collect()
}

fn standard() -> Option<Geraet> {
    u32_lesen(SYSTEM, STANDARD_AUS).map(geraet)
}

fn setzen(g: &Geraet) -> Result<(), String> {
    let a = adr(STANDARD_AUS, GLOBAL);
    let id = g.id;
    let st = unsafe { AudioObjectSetPropertyData(SYSTEM, &a, 0, std::ptr::null(), 4, &id as *const u32 as *const c_void) };
    if st != 0 {
        return Err(format!("CoreAudio-Fehler {st}"));
    }
    // Bestätigung abwarten: CoreAudio übernimmt die Änderung asynchron
    for _ in 0..20 {
        if standard().map(|s| s.id) == Some(id) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err("Die Ausgabe hat die Umstellung nicht übernommen".into())
}

fn virtuell(g: &Geraet) -> bool {
    g.transport == "virtuell" || g.transport == "aggregat" || g.name.to_lowercase().contains("blackhole")
}

/// Bestes echtes Ausgabegerät: Kopfhörer/Headset vor eingebautem Lautsprecher vor allem anderen.
fn bestes_echtes() -> Option<Geraet> {
    let rang = |g: &Geraet| {
        let n = g.name.to_lowercase();
        if ["kopfhörer", "headphone", "airpods", "headset", "buds", "beats"].iter().any(|k| n.contains(k)) || g.transport == "bluetooth" || g.transport == "usb" {
            3
        } else if g.transport == "eingebaut" {
            2
        } else {
            1
        }
    };
    let mut l: Vec<Geraet> = ausgaben().into_iter().filter(|g| !virtuell(g) && g.transport != "airplay" && g.transport != "continuity").collect();
    l.sort_by_key(|g| -rang(g));
    l.into_iter().next()
}

fn finden(wer: &str) -> Option<Geraet> {
    let l = ausgaben();
    let k = wer.to_lowercase();
    l.iter().find(|g| g.uid == wer).or_else(|| l.iter().find(|g| g.name.to_lowercase() == k)).or_else(|| l.iter().find(|g| g.name.to_lowercase().contains(&k))).cloned()
}

fn json_text(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn json(g: &Geraet, std_id: Option<AudioObjectID>) -> String {
    format!(
        "{{\"uid\":{},\"name\":{},\"transport\":{},\"virtuell\":{},\"standard\":{}}}",
        json_text(&g.uid),
        json_text(&g.name),
        json_text(&g.transport),
        virtuell(g),
        std_id == Some(g.id)
    )
}

fn zurueck(uid: &str) -> Result<Geraet, String> {
    let ziel = ausgaben().into_iter().find(|g| g.uid == uid && !uid.is_empty()).or_else(bestes_echtes).ok_or("Kein echtes Ausgabegerät gefunden")?;
    setzen(&ziel)?;
    Ok(ziel)
}

fn log(t: &str) {
    let s = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    eprintln!("{s} tonausgabe-wache: {t}");
}

fn wache(args: &[String]) -> i32 {
    let wert = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let (Some(zu), Some(nur), Some(puls)) = (wert("--zurueck"), wert("--nur-wenn"), wert("--puls")) else {
        eprintln!("wache braucht --zurueck <UID> --nur-wenn <UID> --puls <Datei>");
        return 2;
    };
    let frist = wert("--frist").and_then(|v| v.parse::<u64>().ok()).unwrap_or(20);
    let max = wert("--max").and_then(|v| v.parse::<u64>().ok()).unwrap_or(6 * 3600);
    let start = Instant::now();
    log(&format!("läuft: zurück auf {zu}, solange {puls} frisch ist (Frist {frist} s)"));
    loop {
        std::thread::sleep(Duration::from_millis(500));
        let aktuell = standard().map(|g| g.uid).unwrap_or_default();
        if aktuell != nur {
            log("Ausgabe steht nicht mehr auf dem überwachten Gerät – nichts zu tun, Ende");
            return 0;
        }
        let alter = std::fs::metadata(&puls).and_then(|m| m.modified()).ok().map(|t| SystemTime::now().duration_since(t).map(|d| d.as_secs()).unwrap_or(0));
        let grund = match alter {
            None => Some("Pulsdatei weg".to_string()),
            Some(a) if a > frist => Some(format!("kein Lebenszeichen seit {a} s")),
            _ if start.elapsed().as_secs() > max => Some("Höchstdauer erreicht".to_string()),
            _ => None,
        };
        if let Some(g) = grund {
            return match zurueck(&zu) {
                Ok(z) => {
                    log(&format!("{g} → Ausgabe zurück auf »{}«", z.name));
                    0
                }
                Err(e) => {
                    log(&format!("{g} → Zurückstellen fehlgeschlagen: {e}"));
                    1
                }
            };
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let std_id = standard().map(|g| g.id);
    let code = match args.first().map(String::as_str) {
        Some("liste") => {
            println!("[{}]", ausgaben().iter().map(|g| json(g, std_id)).collect::<Vec<_>>().join(","));
            0
        }
        Some("jetzt") => match standard() {
            Some(g) => {
                println!("{}", json(&g, std_id));
                0
            }
            None => {
                eprintln!("Keine Standard-Ausgabe");
                1
            }
        },
        Some("echt") => match bestes_echtes() {
            Some(g) => {
                println!("{}", json(&g, std_id));
                0
            }
            None => {
                eprintln!("Kein echtes Ausgabegerät gefunden");
                1
            }
        },
        Some("setze") if args.len() >= 2 => match finden(&args[1..].join(" ")) {
            Some(g) => match setzen(&g) {
                Ok(()) => {
                    println!("{}", json(&g, Some(g.id)));
                    0
                }
                Err(e) => {
                    eprintln!("{e}");
                    1
                }
            },
            None => {
                eprintln!("Gerät »{}« nicht gefunden", args[1..].join(" "));
                1
            }
        },
        Some("zurueck") => match zurueck(args.get(1).map(String::as_str).unwrap_or("")) {
            Ok(g) => {
                println!("{}", json(&g, Some(g.id)));
                0
            }
            Err(e) => {
                eprintln!("{e}");
                1
            }
        },
        Some("wache") => wache(&args[1..]),
        _ => {
            eprintln!("Aufruf: tonausgabe liste | jetzt | echt | setze <UID|Name> | zurueck <UID> | wache --zurueck <UID> --nur-wenn <UID> --puls <Datei> [--frist 20] [--max 21600]");
            2
        }
    };
    std::process::exit(code);
}
