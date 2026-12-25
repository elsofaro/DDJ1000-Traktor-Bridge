// DDJ-1000 V4: Traktor metadata -> native macOS HID, no audio I/O.
// Wire format based on documented hardware tests and ddj1000-mixxx protocol notes.
use std::{ffi::{c_void,c_char,CStr},io::{self,BufRead,BufReader,Read,Write},net::{TcpListener,TcpStream},ptr,sync::{Arc,Mutex,mpsc},thread,time::{Duration,Instant,SystemTime,UNIX_EPOCH}};
type Ref=*const c_void;
type Mut=*mut c_void;
type Result<T>=io::Result<T>;
fn err(s:impl Into<String>)->io::Error{io::Error::other(s.into())}
fn check(n:i32,s:&str)->Result<()>{if n==0{Ok(())}else{Err(err(format!("{s}: 0x{:08x}",n as u32)))}}
#[link(name="CoreFoundation",kind="framework")]
extern "C"{
 fn CFStringCreateWithCString(a:Ref,s:*const c_char,e:u32)->Ref;
 fn CFStringGetCString(s:Ref,b:*mut c_char,n:isize,e:u32)->u8;
 fn CFRelease(s:Ref);
 fn CFSetGetCount(s:Ref)->isize;
 fn CFSetGetValues(s:Ref,p:*mut Ref);
 fn CFNumberGetValue(n:Ref,t:isize,p:Mut)->u8;
}
#[link(name="IOKit",kind="framework")]
extern "C"{
 fn IOHIDManagerCreate(a:Ref,o:u32)->Ref;
 fn IOHIDManagerSetDeviceMatching(m:Ref,d:Ref);
 fn IOHIDManagerCopyDevices(m:Ref)->Ref;
 fn IOHIDDeviceGetProperty(d:Ref,k:Ref)->Ref;
 fn IOHIDDeviceOpen(d:Ref,o:u32)->i32;
 fn IOHIDDeviceClose(d:Ref,o:u32)->i32;
 fn IOHIDDeviceSetReport(d:Ref,t:i32,id:isize,r:*const u8,len:isize)->i32;
}
#[link(name="CoreMIDI",kind="framework")]
extern "C"{
 static kMIDIPropertyDisplayName:Ref;
 fn MIDIGetNumberOfDestinations()->usize;
 fn MIDIGetNumberOfSources()->usize;
 fn MIDIGetDestination(i:usize)->u32;
 fn MIDIGetSource(i:usize)->u32;
 fn MIDIObjectGetStringProperty(o:u32,k:Ref,p:*mut Ref)->i32;
 fn MIDIClientCreate(n:Ref,cb:Ref,r:Mut,p:*mut u32)->i32;
 fn MIDIInputPortCreate(c:u32,n:Ref,cb:extern "C" fn(Ref,Mut,Mut),r:Mut,p:*mut u32)->i32;
 fn MIDIOutputPortCreate(c:u32,n:Ref,p:*mut u32)->i32;
 fn MIDIPortConnectSource(p:u32,s:u32,r:Mut)->i32;
 fn MIDIPacketListInit(p:Mut)->Mut;
 fn MIDIPacketListAdd(p:Mut,n:usize,c:Mut,t:u64,len:usize,d:*const u8)->Mut;
 fn MIDISend(p:u32,e:u32,l:Ref)->i32;
 fn MIDIPortDispose(p:u32)->i32;
 fn MIDIClientDispose(p:u32)->i32;
}
unsafe fn cfstr(s:&CStr)->Ref{CFStringCreateWithCString(ptr::null(),s.as_ptr(),0x08000100)}
unsafe fn number(d:Ref,name:&CStr)->Option<i32>{
 let key=cfstr(name);if key.is_null(){return None}
 let v=IOHIDDeviceGetProperty(d,key);CFRelease(key);
 let mut n=0i32;
 if !v.is_null()&&CFNumberGetValue(v,3,(&mut n as *mut i32).cast())!=0{Some(n)}else{None}
}
struct Hid{manager:Ref,set:Ref,dev:Ref,opened:bool}
impl Hid{
 fn find()->Result<Self>{unsafe{
  let m=IOHIDManagerCreate(ptr::null(),0);if m.is_null(){return Err(err("HID manager unavailable"))}
  IOHIDManagerSetDeviceMatching(m,ptr::null());
  let s=IOHIDManagerCopyDevices(m);
  if s.is_null(){CFRelease(m);return Err(err("No HID devices"))}
  let count=CFSetGetCount(s);if count<0||count>4096{CFRelease(s);CFRelease(m);return Err(err("Invalid HID count"))}
  let mut ds=vec![ptr::null();count as usize];CFSetGetValues(s,ds.as_mut_ptr());
  let mds:Vec<_>=ds.into_iter().filter(|d|number(*d,c"VendorID")==Some(0x2b73)&&number(*d,c"ProductID")==Some(0x20)&&number(*d,c"PrimaryUsagePage")==Some(0xffa0)&&number(*d,c"PrimaryUsage")==Some(1)).collect();
  if mds.len()!=1{CFRelease(s);CFRelease(m);return Err(err(format!("Expected one DDJ-1000 HID interface, got {}",mds.len())))}
  Ok(Self{manager:m,set:s,dev:mds[0],opened:false})
 }}
 fn open(&mut self)->Result<()>{check(unsafe{IOHIDDeviceOpen(self.dev,0)},"HID open")?;self.opened=true;Ok(())}
 fn send(&self,p:&[u8;64])->Result<()>{check(unsafe{IOHIDDeviceSetReport(self.dev,1,0,p.as_ptr(),64)},"HID write")}
}
impl Drop for Hid{fn drop(&mut self){unsafe{if self.opened{IOHIDDeviceClose(self.dev,0);}CFRelease(self.set);CFRelease(self.manager);}}}
fn endpoint(input:bool)->Result<u32>{
 let mut out=Vec::new();unsafe{
  let n=if input{MIDIGetNumberOfSources()}else{MIDIGetNumberOfDestinations()};
  for i in 0..n{let e=if input{MIDIGetSource(i)}else{MIDIGetDestination(i)};let mut s=ptr::null();
   if MIDIObjectGetStringProperty(e,kMIDIPropertyDisplayName,&mut s)==0&&!s.is_null(){
    let mut b=[0i8;1024];let ok=CFStringGetCString(s,b.as_mut_ptr(),b.len() as isize,0x08000100);CFRelease(s);
    if ok!=0&&CStr::from_ptr(b.as_ptr()).to_bytes()==b"DDJ-1000"{out.push(e)}
   }
  }
 }
 if out.len()==1{Ok(out[0])}else{Err(err(format!("Expected one DDJ-1000 MIDI {}, got {}",if input{"source"}else{"destination"},out.len())))}
}
struct Rx{partial:Vec<u8>,status:u8,nd:[u8;2],nlen:usize,tx:mpsc::SyncSender<Vec<u8>>}
extern "C" fn callback(list:Ref,ctx:Mut,_:Mut){
 if list.is_null()||ctx.is_null(){return}
 unsafe{
  let Ok(mut r)=(*(ctx as *const Mutex<Rx>)).lock() else{return};
  let n=ptr::read_unaligned(list.cast::<u32>()).min(256);
  let mut pos=(list as *const u8).add(4);
  for _ in 0..n{
   let len=ptr::read_unaligned(pos.add(8).cast::<u16>()) as usize;
   let b=std::slice::from_raw_parts(pos.add(10),len);
   for &v in b{
    if v==0xf0{r.partial.clear();r.partial.push(v);r.status=0;r.nlen=0;}
    else if !r.partial.is_empty(){
     if v==0xf7{r.partial.push(v);let m=std::mem::take(&mut r.partial);let _=r.tx.try_send(m);}
     else if v<128&&r.partial.len()<1024{r.partial.push(v);}
     else if v<0xf8{r.partial.clear();}
    } else if v<0xf8 {
     if v>=0x80 {r.status=if v<0xf0{v}else{0};r.nlen=0;}
     else if r.status!=0 {
      let need=if matches!(r.status&0xf0,0xc0|0xd0){1}else{2};
      let i=r.nlen;if i<2{r.nd[i]=v;r.nlen+=1;}
      if r.nlen>=need {if need==2&&(r.status==0x94 || (matches!(r.status&0xf0,0x80|0x90)&&matches!(r.status&15,7|9|11|13))){let msg=vec![r.status,r.nd[0],r.nd[1]];let _=r.tx.try_send(msg);}r.nlen=0;}
     }
    }
   }
   pos=pos.add(10+len);
   if cfg!(target_arch="aarch64"){pos=((pos as usize+3)&!3) as *const u8;}
  }
 }
}
struct Midi{client:u32,inp:u32,out:u32,dst:u32,rx:mpsc::Receiver<Vec<u8>>,_state:Box<Mutex<Rx>>}
impl Midi{
 fn new()->Result<Self>{
  let src=endpoint(true)?;let dst=endpoint(false)?;
  let(tx,rx)=mpsc::sync_channel(256);let state=Box::new(Mutex::new(Rx{partial:Vec::new(),status:0,nd:[0;2],nlen:0,tx}));
  let mut m=Self{client:0,inp:0,out:0,dst,rx,_state:state};
  unsafe{
   let name=cfstr(c"DDJ1000 HID Bridge 1.1 Standalone Test");if name.is_null(){return Err(err("CFString failed"))}
   let ctx=(&*m._state as *const Mutex<Rx>) as Mut;
   let result=check(MIDIClientCreate(name,ptr::null(),ptr::null_mut(),&mut m.client),"MIDI client")
    .and_then(|_|check(MIDIInputPortCreate(m.client,name,callback,ctx,&mut m.inp),"MIDI input"))
    .and_then(|_|check(MIDIOutputPortCreate(m.client,name,&mut m.out),"MIDI output"))
    .and_then(|_|check(MIDIPortConnectSource(m.inp,src,ptr::null_mut()),"MIDI connect"));
   CFRelease(name);result?;
  }
  Ok(m)
 }
 fn send(&self,d:&[u8])->Result<()>{
  unsafe{let mut b=[0u64;128];let p=b.as_mut_ptr().cast::<c_void>();let cur=MIDIPacketListAdd(p,std::mem::size_of_val(&b),MIDIPacketListInit(p),0,d.len(),d.as_ptr());
  if cur.is_null(){return Err(err("MIDI packet overflow"))}check(MIDISend(self.out,self.dst,p),"MIDI send")}
 }
 fn receive(&self,t:u8)->Result<Vec<(u8,Vec<u8>)>>{
  let expires=Instant::now()+Duration::from_secs(4);
  while let Some(left)=expires.checked_duration_since(Instant::now()){
   let m=self.rx.recv_timeout(left).map_err(|_|err(format!("No reply {t:02x}")))?;
   if let Some((kind,fields))=unframe(&m){if kind==t{return Ok(fields)}}
  }
  Err(err(format!("No reply {t:02x}")))
 }
}
impl Drop for Midi{fn drop(&mut self){unsafe{if self.inp!=0{MIDIPortDispose(self.inp);}if self.out!=0{MIDIPortDispose(self.out);}if self.client!=0{MIDIClientDispose(self.client);}}}}
const HDR:[u8;9]=[0xf0,0,0x40,5,0,0,2,0,0];
const POLL:[u8;12]=[0xf0,0,0x40,5,0,0,2,0,0,0x50,1,0xf7];
fn nib(v:&[u8])->Vec<u8>{v.iter().flat_map(|x|[x>>4,x&15]).collect()}
fn unnib(v:&[u8])->Result<Vec<u8>>{if v.len()%2!=0||v.iter().any(|b|*b>15){return Err(err("Bad packed value"))}Ok(v.chunks_exact(2).map(|p|p[0]<<4|p[1]).collect())}
fn fnv(v:&[u8])->u32{v.iter().fold(0x811c9dc5u32,|h,x|(h^*x as u32).wrapping_mul(0x01000193))}
fn frame(t:u8,fields:&[(u8,&[u8])])->Vec<u8>{let mut a=HDR.to_vec();a.push(t);a.push(0);for (tag,d) in fields{a.extend_from_slice(&[*tag,(d.len()+2) as u8]);a.extend_from_slice(d);}a[10]=(a.len()-9) as u8;a.push(0xf7);a}
fn unframe(a:&[u8])->Option<(u8,Vec<(u8,Vec<u8>)>)>{
 if a.len()<12||!a.starts_with(&HDR)||a.last()!=Some(&0xf7)||a[10] as usize!=a.len()-10{return None}
 let mut i=11;let mut out=Vec::new();while i<a.len()-1{if i+2>a.len()-1{return None}let n=a[i+1] as usize;if n<2||i+n>a.len()-1{return None}out.push((a[i],a[i+2..i+n].to_vec()));i+=n;}
 Some((a[9],out))
}
fn tag(fields:&[(u8,Vec<u8>)],t:u8)->Result<&[u8]>{fields.iter().find(|f|f.0==t).map(|f|f.1.as_slice()).ok_or_else(||err(format!("Missing tag {t}")))}
fn handshake(m:&Midi)->Result<()>{
 m.send(&POLL)?;m.receive(0x11)?;
 let hc=(SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos() as u64).to_be_bytes();
 m.send(&frame(0x12,&[(1,b"PioneerDJ"),(2,b"rekordbox"),(3,&nib(&hc))]))?;
 let f=m.receive(0x13)?;
 if tag(&f,1)?!=b"PioneerDJ"||tag(&f,2)?!=b"DDJ1000"{return Err(err("Unexpected controller"))}
 let r=u32::from_be_bytes(unnib(tag(&f,3)?)?.try_into().map_err(|_|err("Nonce length"))?);
 let k=(r^0x680131fb).to_be_bytes();
 let unit=u32::from_be_bytes(unnib(tag(&f,4)?)?.try_into().map_err(|_|err("Reply length"))?);
 if unit!=fnv(&[hc.as_slice(),k.as_slice()].concat()){return Err(err("Controller reply mismatch"))}
 let answer=fnv(&[r.to_be_bytes().as_slice(),k.as_slice()].concat()).to_be_bytes();
 let fixed=[0x87,0xa0,0x8e,0xea,0xc0,0x90,0x34,0x76,0x0b,0x90];
 m.send(&frame(0x14,&[(1,b"PioneerDJ"),(2,b"rekordbox"),(4,&nib(&answer)),(5,&nib(&fixed))]))?;
 m.receive(0x15)?;m.send(&[0x9f,0x40,0x7f])?;Ok(())
}
const OPEN_MAJOR:[u8;12]=[1,15,5,19,9,23,13,3,17,7,21,11];
fn keycode(raw:&str)->u8{
 let s=raw.trim();
 if s.is_ascii()&&s.len()>=2{
  let (num,last)=s.split_at(s.len()-1);
  if let Ok(n)=num.parse::<usize>(){if (1..=12).contains(&n){
   let (idx,minor)=match last{"m"|"M"=>(n-1,true),"d"|"D"=>(n-1,false),"A"=>((n+4)%12,true),"B"=>((n+4)%12,false),_=>return 0};
   return OPEN_MAJOR[idx]+u8::from(minor)
  }}
 }
 let s=s.replace('♯',"#").replace('♭',"b");
 let mut c=s.chars();let Some(note)=c.next()else{return 0};
 let mut pc=match note.to_ascii_uppercase(){'C'=>0,'D'=>2,'E'=>4,'F'=>5,'G'=>7,'A'=>9,'B'=>11,_=>return 0};
 let rest=c.as_str();let rest=if let Some(r)=rest.strip_prefix('#'){pc+=1;r}else if let Some(r)=rest.strip_prefix('b'){pc+=11;r}else{rest};
 let minor=match rest{""=>false,"m"=>true,_=>return 0};
 let rel=if minor{pc+3}else{pc};
 (2*(rel%12)+1+usize::from(minor)) as u8
}
#[derive(Clone,Debug)]
struct Deck{loaded:bool,bpm:f64,pct:f64,remaining:u32,key:u8,shift:i8,title:String,artist:String,live_audio_id:String,live_file_uri:String,live_xml_size:u32,duration_ms:u32,elapsed_ms:u32,playing:bool,active_cue:i32,cues:[i32;8],grid_bpm_u:u32,grid_offset_us:i64,sync:bool,master:bool,loop_in:i32,loop_out:i32}
impl Default for Deck{fn default()->Self{Self{loaded:false,bpm:0.,pct:0.,remaining:0,key:0,shift:0,title:String::new(),artist:String::new(),live_audio_id:String::new(),live_file_uri:String::new(),live_xml_size:0,duration_ms:0,elapsed_ms:0,playing:false,active_cue:-1,cues:[-1;8],grid_bpm_u:0,grid_offset_us:0,sync:false,master:false,loop_in:-1,loop_out:-1}}}
fn packet(deck:u8,d:&Deck)->[u8;64]{
 let mut p=[0u8;64];p[0]=deck<<4;p[1]=0x21;p[2]=0x12;p[3]=0x0a;p[4]=0x11;
 p[9]=if d.loaded{0xb4}else{0x10};if !d.loaded{return p} p[5]=(if d.master{0x80}else{0})|(if d.sync{0x10}else{0});
 if d.duration_ms>0{p[2]=if d.playing{0x18}else{0x1a};p[11..15].copy_from_slice(&time_bytes(d.elapsed_ms.min(d.duration_ms)));p[15..19].copy_from_slice(&time_bytes(d.duration_ms));if d.active_cue>=0 && (d.active_cue as u32)<=d.duration_ms{let b=(d.active_cue as u32).to_le_bytes();p[31..34].copy_from_slice(&b[..3]);p[55..58].copy_from_slice(&b[..3]);p[58]=1;}}else{let s=d.remaining.min(5999);p[15]=(s/60) as u8;p[16]=(s%60) as u8;}
 let t=(d.bpm*10.0).round() as u16;
 let b=((t%10)<<12)|(t/10);p[21..23].copy_from_slice(&b.to_le_bytes());p[38..40].copy_from_slice(&b.to_le_bytes());
 let v=(d.pct*100.0).round() as i16;p[23..25].copy_from_slice(&v.to_le_bytes());p[27]=0x80;
 if let Some((a,b))=loop_range(d){p[9]|=8;p[10]=loop_label(d,a,b);p[25..28].copy_from_slice(&a.to_le_bytes()[..3]);p[28..31].copy_from_slice(&b.to_le_bytes()[..3]);}
 p[60]=if d.key==0{0}else{d.key|0x80};p[61]=(13+d.shift) as u8;
 p
}
fn parse(body:&str)->Result<(u8,Deck)>{
 let t=body.trim().strip_prefix('{').and_then(|x|x.strip_suffix('}')).ok_or_else(||err("Bad JSON"))?;
 let(mut deck,mut bpm,mut pct,mut rem,mut key,mut shift,mut loaded)=(None,None,None,None,None,None,None);
 let mut extra=Deck::default();
 for pair in t.split(','){let(k,v)=pair.split_once(':').ok_or_else(||err("Bad JSON field"))?;let v=v.trim();
 match k.trim(){
  "\"deck\"" if deck.is_none()=>deck=Some(v.parse::<u8>().map_err(io::Error::other)?),
  "\"bpm\"" if bpm.is_none()=>bpm=Some(v.parse::<f64>().map_err(io::Error::other)?),
  "\"tempo_pct\"" if pct.is_none()=>pct=Some(v.parse::<f64>().map_err(io::Error::other)?),
  "\"remaining_s\"" if rem.is_none()=>rem=Some(v.parse::<u32>().map_err(io::Error::other)?),
  "\"key_text\"" if key.is_none()=>key=Some(v.strip_prefix('"').and_then(|x|x.strip_suffix('"')).ok_or_else(||err("Bad key string"))?),
  "\"shift\"" if shift.is_none()=>shift=Some(v.parse::<i8>().map_err(io::Error::other)?),
  "\"loaded\"" if loaded.is_none()=>loaded=Some(v.parse::<u8>().map_err(io::Error::other)?),
  "\"title_uri\"" => extra.title=v.strip_prefix('"').and_then(|s|s.strip_suffix('"')).ok_or_else(||err("Bad title"))?.to_owned(),
  "\"artist_uri\"" => extra.artist=v.strip_prefix('"').and_then(|s|s.strip_suffix('"')).ok_or_else(||err("Bad artist"))?.to_owned(),
  "\"live_audio_id\"" => {let text=v.strip_prefix('"').and_then(|s|s.strip_suffix('"')).ok_or_else(||err("Bad live audio ID"))?;if text.len()>350||!text.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'+'||b==b'/'||b==b'='){return Err(err("Invalid audio ID"))}extra.live_audio_id=text.to_owned();},
  "\"live_file_uri\"" => extra.live_file_uri=v.strip_prefix('"').and_then(|s|s.strip_suffix('"')).ok_or_else(||err("Bad file URI"))?.to_owned(),
  "\"live_xml_size\"" => extra.live_xml_size=v.parse().map_err(io::Error::other)?,
  "\"duration_ms\"" => extra.duration_ms=v.parse().map_err(io::Error::other)?,
  "\"elapsed_ms\"" => extra.elapsed_ms=v.parse().map_err(io::Error::other)?,
  "\"playing\"" => extra.playing=match v{"0"=>false,"1"=>true,_=>return Err(err("Bad playing"))},
  "\"grid_bpm_u\"" => extra.grid_bpm_u=v.parse().map_err(io::Error::other)?,
  "\"grid_offset_us\"" => extra.grid_offset_us=v.parse().map_err(io::Error::other)?,
  "\"sync\"" => extra.sync=match v{"0"=>false,"1"=>true,_=>return Err(err("Bad sync"))},
  "\"master\"" => extra.master=match v{"0"=>false,"1"=>true,_=>return Err(err("Bad master"))},
  "\"loop_in\"" => extra.loop_in=v.parse().map_err(io::Error::other)?,
  "\"loop_out\"" => extra.loop_out=v.parse().map_err(io::Error::other)?,
  "\"active_cue\"" => extra.active_cue=v.parse().map_err(io::Error::other)?,
  "\"cues\"" => {let text=v.strip_prefix('"').and_then(|s|s.strip_suffix('"')).ok_or_else(||err("Bad cues"))?;let a=text.split(';').map(|s|s.parse::<i32>()).collect::<std::result::Result<Vec<_>,_>>().map_err(io::Error::other)?;extra.cues=a.try_into().map_err(|_|err("Expected 8 cues"))?;},
  _=>return Err(err("Unexpected JSON field"))
 }}
 let deck=deck.ok_or_else(||err("Missing deck"))?;let bpm=bpm.ok_or_else(||err("Missing bpm"))?;let pct=pct.unwrap_or(0.0);let shift=shift.unwrap_or(0);let loaded=loaded.unwrap_or(u8::from(bpm>0.0));
 if !(1..=4).contains(&deck)||!bpm.is_finite()||!(0.0..=999.9).contains(&bpm)||!pct.is_finite()||!(-100.0..=100.0).contains(&pct)||!(-12..=12).contains(&shift)||loaded>1{return Err(err("Invalid values"))}
 let key_text=key.unwrap_or("");let key=keycode(key_text);
 if loaded==1&&key==0&&!key_text.is_empty(){eprintln!("Unrecognized Traktor key: {:?}",key_text)}
 Ok((deck,Deck{loaded:loaded==1,bpm,pct,remaining:rem.unwrap_or(0),key,shift,..extra}))
}
type Store=Arc<Mutex<[Option<(Deck,Instant)>;4]>>;
fn request(s:&mut TcpStream,store:&Store)->Result<()>{
 s.set_read_timeout(Some(Duration::from_secs(2)))?;s.set_write_timeout(Some(Duration::from_secs(2)))?;
 let read=(||{
 let mut r=BufReader::new(&mut *s);let mut line=String::new();
 if r.read_line(&mut line)?==0||line.trim_end().split_whitespace().take(2).collect::<Vec<_>>()!=["POST",endpoint_path()]{return Err(err(format!("Expected POST {}",endpoint_path())))}
 let mut n=None;let mut total=line.len();
 loop{line.clear();if r.read_line(&mut line)?==0{return Err(err("Incomplete headers"))}total+=line.len();if total>8192{return Err(err("Headers too long"))}if line=="\r\n"||line=="\n"{break}if let Some((k,v))=line.split_once(':'){if k.eq_ignore_ascii_case("content-length"){n=Some(v.trim().parse::<usize>().map_err(io::Error::other)?);}}}
 let n=n.ok_or_else(||err("Missing length"))?;if n>8192{return Err(err("Body too long"))}let mut b=vec![0u8;n];r.read_exact(&mut b)?;parse(std::str::from_utf8(&b).map_err(io::Error::other)?)
 })();
 match read{
  Ok((deck,d))=>{let mut st=store.lock().map_err(|_|err("State unavailable"))?;let i=(deck-1) as usize;let changed=st[i].as_ref().is_none_or(|(old,_)|track_id(old)!=track_id(&d)||old.key!=d.key||old.cues!=d.cues||old.sync!=d.sync||old.master!=d.master||old.loop_in!=d.loop_in||old.loop_out!=d.loop_out);if changed{println!("Deck {deck}: loaded={} {:.1} BPM {:+.1}% -{:02}:{:02}, key code {}, shift {}, MASTER={}, SYNC={}",d.loaded,d.bpm,d.pct,d.remaining/60,d.remaining%60,d.key,d.shift,d.master,d.sync);}st[i]=Some((d,Instant::now()));drop(st);s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK")?;}
  Err(e)=>{eprintln!("Request: {e}");s.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")?;}
 }
 Ok(())
}
fn loop_range(d:&Deck)->Option<(u32,u32)>{
 if d.loaded&&d.loop_in>=0&&d.loop_out>d.loop_in&&d.loop_out as u32<=d.duration_ms&&d.loop_out<0x800000{Some((d.loop_in as u32,d.loop_out as u32))}else{None}
}
fn loop_label(d:&Deck,a:u32,b:u32)->u8{
 let bpm=if d.grid_bpm_u>0{d.grid_bpm_u as f64/1e6}else if d.pct>-99.9{d.bpm/(1.+d.pct/100.)}else{0.};
 let beats=(b-a) as f64*bpm/60000.;
 let options=[(1./128.,3),(1./64.,4),(1./32.,5),(1./16.,6),(1./8.,7),(1./4.,8),(1./3.,9),(1./2.,10),(0.75,11),(1.,12),(2.,13),(4.,14),(8.,15),(16.,16),(32.,17),(64.,18),(128.,19),(256.,20),(512.,21)];
 options.into_iter().find(|(n,_)|(beats-n).abs()<=0.015_f64.max(n*0.04)).map(|(_,code)|code).unwrap_or(1)
}
fn wave_with_loop(base:&[u8],d:&Deck)->Vec<u8>{
 let mut w=base.to_vec();
 if w.len()!=4201{return w}
 if let Some((a,b))=loop_range(d){
  let start=(a as u64*600/d.duration_ms as u64) as usize;
  let end=(b as u64*600).div_ceil(d.duration_ms as u64) as usize;
  for i in start.min(599)..end.min(600){
   let off=1+i*7;
   w[off..off+2].copy_from_slice(&0x07e0u16.to_le_bytes());
   w[off+2..off+4].copy_from_slice(&0xafe5u16.to_le_bytes());
  }
 }
 w
}
fn time_bytes(ms:u32)->[u8;4]{
 let ms=ms.min(15_359_999);let frac=(ms%1000) as u16;
 [(ms/60000) as u8,((ms/1000)%60) as u8,frac as u8,(frac>>8) as u8]
}
fn chunked(deck:u8,typ:u8,data:&[u8])->Vec<[u8;64]>{
 let n=data.len().div_ceil(58).max(1);assert!(n<=65535);
 (0..n).map(|i|{let mut p=[0u8;64];p[0]=deck<<4;p[1]=typ;p[2..4].copy_from_slice(&((i+1) as u16).to_le_bytes());p[4..6].copy_from_slice(&(n as u16).to_le_bytes());let start=i*58;let end=(start+58).min(data.len());p[6..6+end-start].copy_from_slice(&data[start..end]);p}).collect()
}
fn hotcue_packets(deck:u8,d:&Deck)->Vec<[u8;64]>{
 let mut data=time_bytes(d.duration_ms).to_vec();
 for i in 0..16{if i<8&&d.cues[i]>=0&&(d.cues[i] as u32)<=d.duration_ms{
  data.extend_from_slice(&[1,0x16]);data.extend_from_slice(&time_bytes(d.cues[i] as u32));
 }else{data.extend_from_slice(&[0;6]);}}
 chunked(deck,0x30,&data)
}
#[derive(Clone,Debug,PartialEq,Eq)]
struct TrackId{title:String,artist:String,live_audio_id:String,live_file_uri:String,len:u32,grid_bpm_u:u32,grid_offset_us:i64}
fn track_id(d:&Deck)->Option<TrackId>{if d.loaded&&d.duration_ms>0&&!d.title.is_empty(){Some(TrackId{title:d.title.clone(),artist:d.artist.clone(),live_audio_id:d.live_audio_id.clone(),live_file_uri:d.live_file_uri.clone(),len:d.duration_ms,grid_bpm_u:d.grid_bpm_u,grid_offset_us:d.grid_offset_us})}else{None}}
mod visual;
mod installer;
fn read_wave(id:&TrackId)->Result<(Vec<u8>,Vec<u8>)>{visual::read_wave(id)}
fn read_art(id:&TrackId)->Result<Vec<u8>>{visual::read_art(id)}
fn artwork_packets(deck:u8,jpeg:&[u8])->Vec<[u8;64]>{
 let mut data=(jpeg.len() as u16).to_le_bytes().to_vec();data.extend_from_slice(jpeg);chunked(deck,0x2b,&data)
}
#[derive(Default)]
struct WaveState{track:Option<TrackId>,queue:std::collections::VecDeque<[u8;64]>,cues:Option<[i32;8]>,ready:bool,waiting:bool,retry:Option<Instant>,base_wave:Option<Vec<u8>>,shown_loop:Option<(u32,u32)>,wave_sent:bool,art_ready:bool,art_waiting:bool,art_retry:Option<Instant>}

const FX_NAMES:[&str;14]=["LOW CUT ECHO","ECHO","MT DELAY","SPIRAL","REVERB","TRANS","ENIGMA JET","FLANGER","PHASER","PITCH","SLIP ROLL","ROLL","MOBIUS SAW","MOBIUS TRI"];
const FX_PROFILE:[usize;14]=[1,0,0,1,2,3,2,4,4,5,6,6,4,4];
const FX_START:[usize;14]=[4,4,4,4,3,2,5,4,4,4,4,4,4,4];
fn pack7(raw:&[u8])->Vec<u8>{
 let mut out=Vec::new();let(mut bits,mut n)=(0u32,0);for &v in raw{bits|=(v as u32)<<n;n+=8;while n>=7{out.push((bits&127) as u8);bits>>=7;n-=7;}}if n!=0{out.push((bits&127)as u8);}out
}
fn fx_name(name:&str)->Vec<u8>{let mut raw=[0u8;33];let b=name.as_bytes();raw[1..1+b.len().min(32)].copy_from_slice(&b[..b.len().min(32)]);let p=pack7(&raw);let mut m=HDR.to_vec();m.extend_from_slice(&[0,0x0a,0,(p.len()+2) as u8,0,p.len() as u8]);m.extend(p);m.push(0xf7);m}
fn fx_beat(label:&str)->Vec<u8>{let mut raw=[0u8;5];let b=label.as_bytes();raw[..b.len().min(5)].copy_from_slice(&b[..b.len().min(5)]);let mut m=HDR.to_vec();m.extend_from_slice(&[0,0x0b]);m.extend(pack7(&raw));m.push(0xf7);m}
fn fx_bpm(bpm:f64)->Vec<u8>{let x=(bpm.clamp(0.,655.35)*100.).round() as u16;let mut m=HDR.to_vec();m.extend_from_slice(&[0,0x0c,0,0,(x>>12) as u8,((x>>8)&15)as u8,((x>>4)&15)as u8,(x&15) as u8,0,0,0xf7]);m}
fn fx_label(effect:usize,step:usize)->String{
 let p=FX_PROFILE[effect];
 match p{0|1=>["1/8","1/4","1/2","3/4","1","1.5","4","4"][step].to_string(),
 3=>["1/8","1/4","1/2","1","1","1","1","1"][step].to_string(),
 4=>["1/2","3/4","1","1.5","2","4","8","16"][step].to_string(),
 5=>["-4","-3","-2","-1","0","+2","+6","+12"][step].to_string(),
 _=>format!("{}%",[5,15,30,45,60,75,90,100][step])}
}
// Note messages for the physical pad banks (all four decks).
fn pad_base(n:u8)->Option<u8>{
 const FX:[u8;16]=[21,21,35,35,39,39,30,30,64,64,1,1,13,13,48,48];
 match n{16..=31=>Some(FX[(n-16)as usize]),32..=47=>Some(35),80..=95=>Some(FX[(n-80)as usize]),96..=111=>Some(21),112..=119=>Some(35),_=>None}
}
fn pad_press(base:u8)->u8{if base==64{1}else{64}}
#[derive(Default)]
struct PadLights{held:std::collections::HashMap<(u8,u8),Instant>,releases:std::collections::HashMap<(u8,u8),Instant>,loop_state:[Option<usize>;4]}
impl PadLights{
 fn loop_index(d:&Deck)->Option<usize>{
  let (a,b)=loop_range(d)?;
  let bpm=d.grid_bpm_u as f64/1e6;
  if bpm<=0.0{return None}
  let beats=(b-a)as f64*bpm/60000.;
  [0.25,0.5,1.,2.,4.,8.,16.,32.].iter().position(|v|((beats-v)/v).abs()<0.08)
 }
 fn color(&self,ch:u8,n:u8)->u8{
  let b=pad_base(n).unwrap_or(0);
  let i=match ch{7=>Some(0),9=>Some(1),11=>Some(2),13=>Some(3),_=>None};
  if (96..=111).contains(&n)&&i.is_some_and(|i|self.loop_state[i]==Some(((n-96)%8)as usize)){pad_press(b)}else{b}
 }
 fn event(&mut self,m:&Midi,status:u8,n:u8,v:u8)->Result<()>{
  let ch=status&15;
  if !matches!(ch,7|9|11|13)||pad_base(n).is_none(){return Ok(())}
  let key=(ch,n);let now=Instant::now();
  if status&0xf0==0x90&&v>0{
   self.releases.remove(&key);self.held.insert(key,now);
   m.send(&[0x90|ch,n,pad_press(pad_base(n).unwrap())])?;
  }else if matches!(status&0xf0,0x80|0x90){
   let start=self.held.remove(&key).unwrap_or(now-Duration::from_millis(100));
   self.releases.insert(key,(start+Duration::from_millis(100)).max(now));
  }
  Ok(())
 }
 fn tick(&mut self,m:&Midi,decks:&[Deck;4])->Result<()>{
  for i in 0..4{
   let new=Self::loop_index(&decks[i]);let old=self.loop_state[i];
   if new!=old{
    self.loop_state[i]=new;let ch=7+2*i as u8;
    for idx in [old,new].into_iter().flatten(){
     for n in [96+idx as u8,104+idx as u8]{
      if !self.held.contains_key(&(ch,n)){m.send(&[0x90|ch,n,self.color(ch,n)])?;}
     }
    }
   }
  }
  let now=Instant::now();
  let ready:Vec<_>=self.releases.iter().filter(|(_,t)|**t<=now).map(|(k,_)|*k).collect();
  for (ch,n) in ready{self.releases.remove(&(ch,n));if !self.held.contains_key(&(ch,n)){m.send(&[0x90|ch,n,self.color(ch,n)])?;}}
  Ok(())
 }
}
struct FxScreen{effect:usize,channel:usize,step:usize,seen:bool,last:(usize,usize,u16),queue:std::collections::VecDeque<Vec<u8>>,next:Instant}
impl FxScreen{
 fn new()->Self{Self{effect:0,channel:1,step:4,seen:false,last:(usize::MAX,0,0),queue:std::collections::VecDeque::new(),next:Instant::now()}}
 fn event(&mut self,n:u8,v:u8){if v==0{return}match n{32..=45=>{self.effect=(n-32)as usize;self.step=FX_START[self.effect];self.seen=true;},16..=22=>{self.channel=(n-16)as usize;self.seen=true;},74=>{self.step=self.step.saturating_sub(1);self.seen=true;},75=>{self.step=(self.step+1).min(7);self.seen=true;},_=>{}}}
 fn tick(&mut self,m:&Midi,decks:&[Deck;4],pads:&mut PadLights)->Result<()>{
  while let Ok(msg)=m.rx.try_recv(){if msg.len()==3 {if msg[0]==0x94{self.event(msg[1],msg[2]);}else{pads.event(m,msg[0],msg[1],msg[2])?;}}}
  pads.tick(m,decks)?;
  if !self.seen{return Ok(())}
  let bpm=if self.channel<4&&decks[self.channel].loaded{decks[self.channel].bpm}else{decks.iter().find(|d|d.loaded&&d.master).or_else(||decks.iter().find(|d|d.loaded&&d.playing)).map(|d|d.bpm).unwrap_or(120.)};
  let bpm100=(bpm.clamp(0.,655.35)*100.).round()as u16;let state=(self.effect,self.step,bpm100);
  if state!=self.last&&self.queue.is_empty(){let name=FX_NAMES[self.effect];let label=fx_label(self.effect,self.step);self.queue.push_back(fx_name(name));self.queue.push_back(fx_beat(&label));self.queue.push_back(fx_bpm(bpm));self.last=state;println!("Beat FX: {} / {} / {:.2} BPM",name,label,bpm);}
  if self.next<=Instant::now(){if let Some(msg)=self.queue.pop_front(){m.send(&msg)?;self.next=Instant::now()+Duration::from_millis(20);}}
  Ok(())
 }
}

// DDJ-1000 MIDI note 91: white ring=1, off=0. Only flash close to track end.
fn end_warning(d:&Deck)->bool{
 if !d.loaded||!d.playing||d.duration_ms==0||loop_range(d).is_some(){return false}
 let left=d.duration_ms.saturating_sub(d.elapsed_ms);
 let speed=(1.+d.pct/100.).max(0.01);
 left>0 && left as f64/speed<=30000.
}
// Performance-mode ring: status report 0x21 byte 4 bit 0.
// The same packet owns the ring state; MIDI note 91 cannot override it.
fn set_ring(p:&mut [u8;64],lit:bool){p[4]=(p[4]&!1)|u8::from(lit);}
struct EndWarning{active:bool,lit:bool,next:Instant}
impl EndWarning{
 fn new()->Self{Self{active:false,lit:true,next:Instant::now()}}
 fn tick(&mut self,deck:usize,d:&Deck)->bool{
  let now=Instant::now();
  if !end_warning(d){
   if self.active{println!("Deck {}: end warning cleared",deck+1);}
   self.active=false;self.lit=true;self.next=now;return true;
  }
  if !self.active{
   println!("Deck {}: end warning active, {:.1} seconds left (HID ring)",deck+1,d.duration_ms.saturating_sub(d.elapsed_ms) as f64/1000.);
   self.active=true;self.lit=true;self.next=now;
  }
  if now>=self.next{
   self.lit=!self.lit;
   let left=d.duration_ms.saturating_sub(d.elapsed_ms)as f64/(1.+d.pct/100.).max(0.01);
   self.next=now+Duration::from_millis((200.+800.*(left/30000.).clamp(0.,1.))as u64);
  }
  self.lit
 }
}
fn display(store:&Store)->Result<()>{
 let mut h=Hid::find()?;h.open()?;let m=Midi::new()?;handshake(&m)?;println!("DDJ-1000 HID session accepted");
 let mut last=Instant::now()-Duration::from_secs(1);
 let (tx,rx)=mpsc::channel::<(usize,TrackId,Result<(Vec<u8>,Vec<u8>)>)>();
 let (art_tx,art_rx)=mpsc::channel::<(usize,TrackId,Result<Vec<u8>>)>();
 let mut states=std::array::from_fn::<_,4,_>(|_|WaveState::default());let mut fx_screen=FxScreen::new();let mut pads=PadLights::default();let mut end_warnings=std::array::from_fn::<_,4,_>(|_|EndWarning::new());
 loop{
  if last.elapsed()>=Duration::from_millis(200){m.send(&POLL)?;last=Instant::now();}
  let records=store.lock().map_err(|_|err("State unavailable"))?.clone();
  let decks=records.map(|d|d.filter(|(_,t)|t.elapsed()<Duration::from_secs(6)).map(|(d,_)|d).unwrap_or_default());
  fx_screen.tick(&m,&decks,&mut pads)?;

  for i in 0..4{
   let d=&decks[i];let s=&mut states[i];let deck=(i+1) as u8;let id=track_id(d);
   if s.track!=id{
    let had=s.track.is_some();*s=WaveState::default();s.track=id;
    if had{s.queue.extend(artwork_packets(deck,&[]));s.queue.extend(chunked(deck,0x2f,&[0,0]));s.queue.extend(chunked(deck,0x2c,&[0;4201]));}
   }
   if let Some(id)=s.track.clone(){
    if !s.art_ready&&!s.art_waiting&&s.art_retry.is_none_or(|t|t.elapsed()>Duration::from_secs(10)){
     s.art_waiting=true;s.art_retry=Some(Instant::now());let tx=art_tx.clone();let aid=id.clone();
     thread::spawn(move||{let r=read_art(&aid);let _=tx.send((i,aid,r));});
    }
    if !s.ready&&!s.waiting&&s.retry.is_none_or(|t|t.elapsed()>Duration::from_secs(10)){
     s.waiting=true;s.retry=Some(Instant::now());println!("Deck {}: live grid {:.6} BPM, offset {:.3} ms, live XML {} chars, audio ID present {}",i+1,id.grid_bpm_u as f64/1e6,id.grid_offset_us as f64/1000.,d.live_xml_size,!id.live_audio_id.is_empty());let tx=tx.clone();
     thread::spawn(move||{let r=read_wave(&id);let _=tx.send((i,id,r));});
    }
    if s.cues!=Some(d.cues){s.cues=Some(d.cues);if s.ready{s.queue.extend(hotcue_packets(deck,d));}}
   }
   let mut status=packet(deck,d);set_ring(&mut status,end_warnings[i].tick(i,d));h.send(&status)?;
  }
  while let Ok((i,id,result))=art_rx.try_recv(){
   let s=&mut states[i];if s.track.as_ref()!=Some(&id){continue}s.art_waiting=false;
   match result{
    Ok(j) if !j.is_empty()=>{s.art_ready=true;s.queue.extend(artwork_packets((i+1) as u8,&j));println!("Deck {}: cached cover {} bytes queued",i+1,j.len());}
    Ok(_)=>{s.art_ready=true;println!("Deck {}: no saved cover",i+1);}
    Err(e)=>eprintln!("Deck {}: artwork pending: {e}",i+1)
   }
  }
  while let Ok((i,id,result))=rx.try_recv(){
   let s=&mut states[i];if s.track.as_ref()!=Some(&id){continue}s.waiting=false;
   match result{
    Ok((g,w))=>{let deck=(i+1) as u8;s.ready=true;s.queue.extend(chunked(deck,0x2f,&g));s.queue.extend(hotcue_packets(deck,&decks[i]));s.base_wave=Some(w);println!("Deck {deck}: waveform and {} beat grid entries queued", (g.len()-2)/4);}
    Err(e)=>eprintln!("Deck {}: waveform pending: {e}",i+1),
   }
  }
  for i in 0..4{
   let s=&mut states[i];
   if s.queue.is_empty(){
    if let Some(w)=&s.base_wave{
     let range=loop_range(&decks[i]);
     if s.shown_loop!=range || !s.wave_sent{
      let colored=wave_with_loop(w,&decks[i]);s.queue.extend(chunked((i+1) as u8,0x2c,&colored));
      s.wave_sent=true;s.shown_loop=range;
     }
    }
   }
   if let Some(p)=s.queue.pop_front(){h.send(&p)?;}
  }
  thread::sleep(Duration::from_millis(8));
 }
}
fn profile()->Result<&'static str>{
 let args=std::env::args().collect::<Vec<_>>();
 let a=args.iter().any(|a|a=="--tp3");let b=args.iter().any(|a|a=="--tp4");
 if a&&b{return Err(err("Choose only one Traktor profile"))}
 if a{return Ok("3.11.1")}if b{return Ok("4.5.0")}
 use std::io::IsTerminal;
 if !io::stdin().is_terminal(){return Err(err("Choose --tp3 or --tp4"))}
 print!("Select Traktor: [3] Pro 3.11.1 / [4] Pro 4.5.0: ");io::stdout().flush()?;
 let mut s=String::new();io::stdin().read_line(&mut s)?;
 match s.trim(){"3"=>Ok("3.11.1"),"4"=>Ok("4.5.0"),_=>Err(err("Enter 3 or 4"))}
}
pub(crate) fn tp4()->bool{std::env::var("DDJ_TRAKTOR_VERSION").ok().as_deref()==Some("4.5.0")}
fn endpoint_path()->&'static str{if tp4(){"/bpm4"}else{"/bpm"}}
fn main()->Result<()>{
 let args=std::env::args().collect::<Vec<_>>();
 if args.iter().any(|a|a=="--version"){println!("DDJ-1000 Universal Bridge 1.1 (Traktor Pro 3.11.1 / 4.5.0)");return Ok(())}
 if args.iter().any(|a|a=="--help"||a=="-h"){println!("ddj1000-bridge-1.1 [--tp3 | --tp4] [--install-qml | --install-qml-gui | --check-qml | --check [--offline]]\nWithout profile flag, choose the Traktor version interactively.");return Ok(())}
 let tp=profile()?;
 std::env::set_var("DDJ_TRAKTOR_VERSION",tp);
 println!("Traktor collection: {}",tp);
 if args.iter().any(|a|a=="--install-qml-gui"){return installer::install(true)}
 if args.iter().any(|a|a=="--install-qml"){return installer::install(false)}
 if args.iter().any(|a|a=="--check-qml"){return installer::check_qml()}
 if args.iter().any(|a|a=="--check-track"){return visual::check_track()}
 if args.iter().any(|a|a=="--check-file"){return visual::check_file()}
 if args.iter().any(|a|a=="--check"){
  let mut d=Deck{loaded:true,playing:true,duration_ms:120000,elapsed_ms:90000,..Deck::default()};
  assert!(end_warning(&d));d.elapsed_ms=89999;assert!(!end_warning(&d));d.elapsed_ms=96000;d.playing=false;assert!(!end_warning(&d));d.playing=true;d.loop_in=90000;d.loop_out=100000;assert!(!end_warning(&d));d.loop_in=-1;d.loop_out=-1;assert!(end_warning(&d));d.elapsed_ms=120000;assert!(!end_warning(&d));
  let mut ring=packet(1,&Deck::default());let prev=ring;set_ring(&mut ring,false);assert_eq!(ring[4],0x10);assert_eq!(&ring[5..],&prev[5..]);set_ring(&mut ring,true);assert_eq!(ring,prev);
  assert_eq!(pad_base(16),Some(21));assert_eq!(pad_base(32),Some(35));assert_eq!(pad_base(96),Some(21));assert_eq!(pad_base(112),Some(35));assert_eq!(pad_base(0),None);assert_ne!(pad_press(64),64);
  assert_eq!(fx_name("LOW CUT ECHO")[11..15],[0,40,0,38]);assert_eq!(fx_beat("1")[11..17],[0x31,0,0,0,0,0]);assert_eq!(fx_bpm(127.10)[13..17],[3,1,10,6]);assert!(fx_name("REVERB")[1..fx_name("REVERB").len()-1].iter().all(|v|*v<128));
  assert_eq!(fnv(&b"PioneerD".iter().map(|b|!b).collect::<Vec<_>>()),0x680131fb);
  assert_eq!(unframe(&frame(0x12,&[(3,b"1234")])).unwrap().1[0].1,b"1234");
  for (s,k) in [("C",1),("Am",2),("1d",1),("1m",2),("8B",1),("8A",2),("11m",22),("12m",12),("Gm",22),("Dm",12),("F#m",20),("6B",21),("7A",12),("None",0)]{assert_eq!(keycode(s),k,"key {s}")}
  let(d,a)=parse(r#"{"deck":1,"bpm":123.4,"tempo_pct":0,"remaining_s":138,"key_text":"1d","shift":0,"loaded":1}"#)?;let p=packet(d,&a);
  assert_eq!((p[2],p[15],p[16],p[60],p[61]),(0x12,2,18,0x81,13));assert_eq!(&p[21..23],&[123,64]);
  let(d,a)=parse(r#"{"deck":2,"bpm":145.6,"tempo_pct":5,"remaining_s":342,"key_text":"8A","shift":0,"loaded":1}"#)?;let p=packet(d,&a);
  assert_eq!((p[15],p[16],p[60]),(5,42,0x82));assert_eq!(&p[23..25],&500i16.to_le_bytes());
  assert!(parse(r#"{"deck":5,"bpm":100}"#).is_err()); for deck in 1..=4{ let (n,d)=parse(&format!(r#"{{"deck":{},"bpm":100}}"#,deck))?; assert_eq!(n,deck);assert_eq!(packet(n,&d)[0],deck<<4); assert_eq!(chunked(n,0x2c,&[1;4201])[0][0],deck<<4); }assert!(parse(r#"{"deck":1,"bpm":NaN}"#).is_err());
  let (_,x)=parse(r#"{"deck":1,"bpm":87,"title_uri":"Example%20Track","artist_uri":"Example%20Artist","duration_ms":270446,"elapsed_ms":62450,"playing":1,"active_cue":1300,"cues":"1000;-1;62000;-1;-1;-1;-1;-1"}"#)?;
  assert_eq!(packet(1,&x)[11..15],[1,2,194,1]);assert_eq!(packet(1,&x)[2],0x18);
  let cues=hotcue_packets(1,&x);assert_eq!(cues.len(),2);assert_eq!(cues[0][10..16],[1,0x16,0,1,0,0]);
  let w=vec![0u8;4201];assert_eq!(chunked(1,0x2c,&w).len(),73);
  let (_,x)=parse(r#"{"deck":1,"bpm":87,"master":1,"sync":1}"#)?;assert_eq!(packet(1,&x)[5],0x90);let (_,y)=parse(r#"{"deck":2,"bpm":87,"master":0,"sync":1}"#)?;assert_eq!(packet(2,&y)[5],0x10);
  let (_,x)=parse(r#"{"deck":1,"bpm":120,"duration_ms":100000,"loop_in":20000,"loop_out":22000}"#)?;let p=packet(1,&x);assert_eq!(p[9],0xbc);assert_eq!(p[10],14);assert_eq!(&p[25..28],&[32,78,0]);let w=wave_with_loop(&vec![0;4201],&x);assert_eq!(&w[1+120*7..3+120*7],&0x07e0u16.to_le_bytes());assert_eq!(w[1+119*7],0);
  let j=vec![0u8;512];let a=artwork_packets(1,&j);assert_eq!(&a[0][6..8],&(j.len() as u16).to_le_bytes());
  if std::env::args().any(|a|a=="--offline"){println!("DDJ-1000 Universal Bridge 1.1 offline protocol, waveform, grid and hotcue tests passed");return Ok(())}
  let _hid=Hid::find()?;println!("V5 protocol, key and parser checks passed; HID and MIDI endpoints: {} / {}",endpoint(true)?,endpoint(false)?);return Ok(())
 }
 let listener=TcpListener::bind("127.0.0.1:18765")?;
 let store:Store=Arc::new(Mutex::new([None,None,None,None]));let other=store.clone();
 thread::spawn(move||loop{if let Err(e)=display(&other){eprintln!("HID session: {e}; retry in 2 seconds");thread::sleep(Duration::from_secs(2));}});
 println!("DDJ-1000 Universal Bridge 1.1 listening on http://127.0.0.1:18765{}",endpoint_path());
 for incoming in listener.incoming(){match incoming{Ok(mut s)=>if let Err(e)=request(&mut s,&store){eprintln!("HTTP: {e}")},Err(e)=>eprintln!("Accept: {e}")}}
 Ok(())
}
