//! Embedded, reversible patch installer (macOS).
use super::{Result,err};
use std::{fs,path::{Path,PathBuf},process::Command,io::Write,time::{SystemTime,UNIX_EPOCH}};
const MODULE:&str=include_str!("bridge-module.qml.txt");
fn app()->PathBuf{std::env::var_os("TRAKTOR_APP").map(PathBuf::from).unwrap_or_else(||PathBuf::from(if super::tp4(){"/Applications/Native Instruments/Traktor Pro 4/Traktor Pro 4.app"}else{"/Applications/Native Instruments/Traktor Pro 3/Traktor.app"}))}
fn patch(text:&str)->Result<String>{
 let m=text.find("\nMapping").ok_or_else(||err("Mapping block not found"))?+8;
 let offset=text[m..].find('{').ok_or_else(||err("Mapping block missing brace"))?+m;
 if !text[m..offset].trim().is_empty(){return Err(err("Unexpected Mapping block"))}
 let at=offset+1;
 let end=if text[at..].starts_with("  // DDJ1000:"){
   let anchor="  //------------------------------------------------------------------------------------------------------------------\n  // LOOP/BEATJUMP SIZE SETTINGS";
   at+text[at..].find(anchor).ok_or_else(||err("Unknown DDJ1000 module; refusing to overwrite"))?
 }else{if text.contains("ddj1000BpmBridge"){return Err(err("Unknown existing bridge; refusing to overwrite"))}at};
 let module=if super::tp4(){MODULE.replace("127.0.0.1:18765/bpm","127.0.0.1:18765/bpm4")}else{MODULE.to_string()};
 Ok(format!("{}{}{}",&text[..at],module,&text[end..]))
}
fn qml(app:&Path)->PathBuf{app.join("Contents/Resources/qml/CSI/D2/D2.qml")}
fn validate_app(app:&Path)->Result<()> {
 let out=Command::new("/usr/libexec/PlistBuddy").args(["-c","Print CFBundleShortVersionString"]).arg(app.join("Contents/Info.plist")).output()?;
 let expected=if super::tp4(){"4.5.0"}else{"3.11.1"};if !out.status.success()||String::from_utf8_lossy(&out.stdout).split_whitespace().next()!=Some(expected){return Err(err(format!("Expected Traktor {expected} at {}",app.display())))}Ok(())
}
pub(super) fn check_qml()->Result<()>{
 let a=app();validate_app(&a)?;let p=qml(&a);let current=fs::read_to_string(p)?;let new=patch(&current)?;
 if new==current{println!("QML module already current; no update required")}else{println!("QML patch can be prepared; install with --install-qml after closing Traktor")}
 Ok(())
}
pub(super) fn install(gui:bool)->Result<()>{
 let process=if super::tp4(){"Traktor Pro 4"}else{"Traktor"};
 let ps=Command::new("/usr/bin/pgrep").args(["-x",process]).status()?;
 match ps.code(){Some(0)=>return Err(err("Close Traktor before installing")),Some(1)=>{},_=>return Err(err("Cannot verify Traktor is closed; run installer in Terminal"))}
 let app=app();validate_app(&app)?;
 let p=qml(&app);let current=fs::read_to_string(&p)?;let new=patch(&current)?;
 if new==current{println!("QML module already current; no update required");return Ok(())}
 let home=std::env::var_os("HOME").ok_or_else(||err("HOME unavailable"))?;
 let dir=PathBuf::from(home).join("Library/Application Support/Bridge Traktor DDJ-1000/backups");fs::create_dir_all(&dir)?;
 let stamp=SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
 let backup=dir.join(format!("D2.{}.before-{stamp}.qml",if super::tp4(){"TP4"}else{"TP3"}));
 fs::OpenOptions::new().create_new(true).write(true).open(&backup)?.write_all(current.as_bytes())?;
 if fs::read(&backup)?!=current.as_bytes(){return Err(err("Backup verification failed"))}
 let tmp=std::env::temp_dir().join(format!("ddj1000-qml-{stamp}.tmp"));
 let mut f=fs::OpenOptions::new().create_new(true).write(true).open(&tmp)?;f.write_all(new.as_bytes())?;drop(f);
 let result=(||{if fs::read(&p)?!=current.as_bytes(){return Err(err("D2.qml changed during setup; retry"))}
   let status=if gui {
    // Admin rights are requested only for the single verified QML copy.
    // Pass paths via AppleScript argv, not source interpolation.
    let script=r#"on run argv
      set src to quoted form of item 1 of argv
      set dest to quoted form of item 2 of argv
      do shell script "/bin/cp " & src & " " & dest with administrator privileges
    end run"#;
    Command::new("/usr/bin/osascript").args(["-e",script]).arg(&tmp).arg(&p).status()?
   }else{Command::new("/usr/bin/sudo").arg("/bin/cp").arg(&tmp).arg(&p).status()?};
   if !status.success(){return Err(err("QML installation cancelled or failed"))}
   if fs::read(&p)?!=new.as_bytes(){return Err(err("QML install verification failed"))}
   println!("Installed QML. Backup: {}",backup.display());Ok(())
 })();let _=fs::remove_file(tmp);result
}
