//! Native visual-data backend. No subprocesses, no network, no audio output.
use super::{TrackId,Result,err};
use std::{fs,fs::File,io::{Read,Seek,SeekFrom},path::{Path,PathBuf}};
use base64::{Engine as _,engine::general_purpose::STANDARD};
use roxmltree::Document;
use rustfft::{FftPlanner,num_complex::Complex32};
use symphonia::core::{audio::SampleBuffer,codecs::{DecoderOptions,CODEC_TYPE_NULL},formats::FormatOptions,io::MediaSourceStream,meta::MetadataOptions,probe::Hint,errors::Error as DecodeError};

fn root()->Result<PathBuf>{
 if let Some(p)=std::env::var_os("DDJ_TRAKTOR_ROOT"){return Ok(PathBuf::from(p))}
 let home=std::env::var_os("HOME").ok_or_else(||err("HOME unavailable"))?;
 Ok(PathBuf::from(home).join(if super::tp4(){"Documents/Native Instruments/Traktor 4.5.0"}else{"Documents/Native Instruments/Traktor 3.11.1"}))
}
fn unquote(s:&str)->String{
 let mut v=Vec::new();let b=s.as_bytes();let mut i=0;
 while i<b.len(){if b[i]==b'%'&&i+2<b.len(){if let Ok(x)=u8::from_str_radix(std::str::from_utf8(&b[i+1..i+3]).unwrap_or(""),16){v.push(x);i+=3;continue}}v.push(b[i]);i+=1;}
 String::from_utf8_lossy(&v).into_owned()
}
fn local_path(s:&str)->Option<PathBuf>{
 let s=unquote(s);
 let q=if let Some(x)=s.strip_prefix("file://localhost/"){PathBuf::from(format!("/{}",unquote(x)))}
 else if let Some(x)=s.strip_prefix("file://"){if !x.starts_with('/'){return None}PathBuf::from(unquote(x))}
 else if s.contains("://"){return None}else{PathBuf::from(s)};
 (q.is_absolute()&&q.is_file()).then_some(q)
}
#[derive(Clone,Default)]
struct Entry{audio_id:String,path:Option<PathBuf>,len:u32,bpm:f64,markers:Vec<f64>,segments:Vec<(f64,f64)>,cover:String}
fn location(n:roxmltree::Node<'_, '_>)->Option<PathBuf>{
 let dir=n.attribute("DIR")?.replace("/:","/");
 let file=n.attribute("FILE")?;let volume=n.attribute("VOLUME").unwrap_or("");
 let p=PathBuf::from(&dir).join(file);
 if p.is_absolute()&&p.is_file(){return Some(p)}
 if !volume.is_empty(){let p=PathBuf::from("/Volumes").join(volume).join(dir.trim_start_matches('/')).join(file);if p.is_file(){return Some(p)}}
 None
}
fn candidates(id:&TrackId,root:&Path)->Result<Vec<Entry>>{
 let xml=fs::read_to_string(root.join("collection.nml"))?;
 let doc=Document::parse(&xml).map_err(|e|err(format!("Collection XML: {e}")))?;
 let title=unquote(&id.title);let artist=unquote(&id.artist);
 let mut found=Vec::new();
 if let Some(coll)=doc.descendants().find(|x|x.has_tag_name("COLLECTION")){
 for n in coll.children().filter(|x|x.has_tag_name("ENTRY")){
  if n.attribute("TITLE").unwrap_or("")!=title||n.attribute("ARTIST").unwrap_or("")!=artist{continue}
  let Some(info)=n.children().find(|x|x.has_tag_name("INFO"))else{continue};
  let Some(d)=info.attribute("PLAYTIME_FLOAT").and_then(|v|v.parse::<f64>().ok()).filter(|v|v.is_finite()&&*v>=0.)else{continue};
  let d=(d*1000.).round() as u32;
  if d.abs_diff(id.len)>2000{continue}
  let mut markers:Vec<f64>=n.children().filter(|x|x.has_tag_name("CUE_V2")&&x.attribute("TYPE")==Some("4")).filter_map(|x|x.attribute("START")?.parse::<f64>().ok()).filter(|x|x.is_finite()).collect();
  markers.sort_by(f64::total_cmp);
  let mut segments:Vec<(f64,f64)>=n.children().filter(|x|x.has_tag_name("CUE_V2")&&x.attribute("TYPE")==Some("4")).filter_map(|x|Some((x.attribute("START")?.parse::<f64>().ok()?,x.children().find(|g|g.has_tag_name("GRID"))?.attribute("BPM")?.parse::<f64>().ok()?))).filter(|(t,b)|t.is_finite()&&b.is_finite()&&*b>30.&&*b<300.).collect();
  segments.sort_by(|x,y|x.0.total_cmp(&y.0));
  found.push(Entry{audio_id:n.attribute("AUDIO_ID").unwrap_or("").into(),path:n.children().find(|x|x.has_tag_name("LOCATION")).and_then(location),len:d,bpm:n.children().find(|x|x.has_tag_name("TEMPO")).and_then(|x|x.attribute("BPM")?.parse().ok()).unwrap_or(0.),markers,segments,cover:info.attribute("COVERARTID").unwrap_or("").into()});
 }}
 Ok(found)
}
fn choose(id:&TrackId,entries:&[Entry])->(Option<Entry>,Option<PathBuf>){
 if let Some(p)=local_path(&id.live_file_uri){
  let e=entries.iter().filter(|e|e.path.as_ref()==Some(&p)).min_by_key(|e|e.len.abs_diff(id.len)).cloned();
  return (e,Some(p))
 }
 let Some(first)=entries.first()else{return (None,None)};
 let all_same=first.path.is_some()&&entries.iter().all(|e|e.path==first.path);
 let all_id=!first.audio_id.is_empty()&&entries.iter().all(|e|e.audio_id==first.audio_id);
 if all_same||all_id{let e=entries.iter().min_by_key(|e|e.len.abs_diff(id.len)).unwrap().clone();let p=if all_same {e.path.clone()}else{None};(Some(e),p)}else{(None,None)}
}
fn hashid(id:&str)->Option<PathBuf>{
 let b=STANDARD.decode(id).ok()?;if b.len()!=256{return None}
 let mut data=b;data.extend_from_slice(&[0;64]);
 let mut state=[0x67452301u32,0xefcdab89,0x98badcfe,0x10325476];
 let sh=[[7,12,17,22],[5,9,14,20],[4,11,16,23],[6,10,15,21]];
 for block in data.chunks_exact(64){
  let m:Vec<u32>=block.chunks_exact(4).map(|p|u32::from_le_bytes(p.try_into().unwrap())).collect();
  let [mut a,mut b,mut c,mut d]=state;
  for i in 0..64{
   let (f,g)=match i{0..=15=>((b&c)|(!b&d),i),16..=31=>((d&b)|(!d&c),(5*i+1)%16),32..=47=>(b^c^d,(3*i+5)%16),_=>(c^(b|!d),(7*i)%16)};
   let k=((i as f64+1.).sin().abs()*4294967296.).floor() as u32;
   let q=a.wrapping_add(f).wrapping_add(k).wrapping_add(m[g]);
   (a,b,c,d)=(d,b.wrapping_add(q.rotate_left(sh[i/16][i%4])),b,c);
  }
  for (s,x) in state.iter_mut().zip([a,b,c,d]){*s=s.wrapping_add(x)}
 }
 let alpha=b"ABCDEFGHIJKLMNOPQRSTUVWXYZ012345";
 let name:String=state.iter().flat_map(|w|(0..32).step_by(5).map(move |i|alpha[((w>>i)&31)as usize] as char)).collect();
 Some(PathBuf::from(format!("{:03}/{}",state[0]&127,name)))
}
fn le32(b:&[u8])->Option<u32>{Some(u32::from_le_bytes(b.get(..4)?.try_into().ok()?))}
fn base91(s:&[u8])->Vec<u8>{
 let alpha=b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789!#$%&()*+,./:;<=>?@[]^_\x60{|}~\"";
 let mut v:Option<u32>=None;let mut buf=0u32;let mut n=0u32;let mut out=Vec::new();
 for &c in s{let Some(x)=alpha.iter().position(|v|*v==c).map(|i|i as u32)else{continue};if let Some(y)=v.take(){let val=y+x*91;buf|=val<<n;n+=if val&8191>88{13}else{14};while n>=8{out.push(buf as u8);buf>>=8;n-=8}}else{v=Some(x)}}
 if let Some(v)=v{out.push((buf|(v<<n))as u8)}out
}
fn find_auid(raw:&[u8],depth:u8)->Option<&[u8]>{
 if depth>20{return None}
 let mut p=0;while p+12<=raw.len(){let size=le32(&raw[p+4..])? as usize;let nc=le32(&raw[p+8..])?;let start=p+12;let end=start.checked_add(size)?;let payload=raw.get(start..end)?;
 if &raw[p..p+4]==b"DIUA"&&size==260&&le32(payload)==Some(256){return payload.get(4..)}
 if nc>0{if let Some(x)=find_auid(payload,depth+1){return Some(x)}}
 if size==0{return None}p=end;
 }None
}
fn tag_id(path:&Path)->Option<String>{
 let mut f=File::open(path).ok()?;let mut h=[0;10];f.read_exact(&mut h[..4]).ok()?;
 let raw=if &h[..4]==b"fLaC"{
  let mut answer=None;
  for _ in 0..128{let mut bh=[0;4];f.read_exact(&mut bh).ok()?;let end=bh[0]&128!=0;let typ=bh[0]&127;let size=((bh[1]as usize)<<16)|((bh[2]as usize)<<8)|bh[3]as usize;
   if typ==4{let mut block=vec![0;size];f.read_exact(&mut block).ok()?;let vendor=le32(&block)? as usize;let mut i=vendor.checked_add(4)?;let count=le32(block.get(i..)?)? as usize;i+=4;for _ in 0..count.min(100000){let len=le32(block.get(i..)?)? as usize;i+=4;let c=block.get(i..i.checked_add(len)?)?;i+=len;if c.len()>9&&c[..9].eq_ignore_ascii_case(b"TRAKTOR4="){answer=Some(base91(&c[9..]));break}}
   }else{f.seek(SeekFrom::Current(size as i64)).ok()?;}
   if end||answer.is_some(){break}
  }answer?
 }else if &h[..3]==b"ID3"&&matches!(h[3],3|4){
  f.read_exact(&mut h[4..]).ok()?;if h[5]&0x80!=0{return None}
  let sync=|b:&[u8]|b.iter().fold(0usize,|x,&v|(x<<7)|((v&127)as usize));
  let len=sync(&h[6..10]);if len>32*1024*1024{return None}
  let mut data=vec![0;len];f.read_exact(&mut data).ok()?;let mut i=0;let mut answer=None;
  while i+10<=len{if data[i]==0{break}let size=if h[3]==4{sync(&data[i+4..i+8])}else{u32::from_be_bytes(data[i+4..i+8].try_into().ok()?)as usize};
   let p=data.get(i+10..i.checked_add(10+size)?)?;if &data[i..i+4]==b"PRIV"{if let Some(k)=p.iter().position(|&x|x==0){if &p[..k]==b"TRAKTOR4"{answer=Some(p[k+1..].to_vec());break}}}i+=10+size;
  }answer?
 }else{return None};
 if raw.get(..4)!=Some(b"DMRT"){return None}let v=find_auid(&raw,0)?;if v.len()==256{Some(STANDARD.encode(v))}else{None}
}
fn rgb565(r:f64,g:f64,b:f64)->u16{(((r.clamp(0.,255.)*31./255.).round_ties_even() as u16)<<11)|(((g.clamp(0.,255.)*63./255.).round_ties_even() as u16)<<5)|((b.clamp(0.,255.)*31./255.).round_ties_even() as u16)}
fn put_pixel(out:&mut Vec<u8>,rgb:[f64;3],amp:f64){
 let mx=rgb.iter().copied().fold(0.,f64::max);let rgb=rgb.map(|v|if mx>1e-12{255.*v/mx}else{0.});
 let height=(40.*(amp-0.010)/(0.061-0.010)).round_ties_even().clamp(0.,40.)as u8;
 let [r,g,b]=rgb.map(|v|v*0.85);out.extend_from_slice(&rgb565(r,g,b).to_le_bytes());
 let [r,g,b]=rgb.map(|v|v+(255.-v)*0.18);out.extend_from_slice(&rgb565(r,g,b).to_le_bytes());
 out.extend_from_slice(&[height,(height as f64*0.32).round_ties_even()as u8,0]);
}
fn native_wave(path:&Path)->Result<Vec<u8>>{
 let raw=fs::read(path)?;
 if raw.len()<25||&raw[..5]!=b"\x06PRTS"{return Err(err("Bad stripe header"))}
 let ver=le32(&raw[5..]).unwrap();let scale=f32::from_le_bytes(raw[9..13].try_into().unwrap())as f64;
 let bs=le32(&raw[13..]).unwrap()as usize;let bc=le32(&raw[17..]).unwrap()as usize;let sc=le32(&raw[21..]).unwrap()as usize;
 let n=bs.checked_mul(bc).ok_or_else(||err("Stripe overflow"))?;
 if ver!=2||n==0||n>16_000_000||raw.len()!=25+4*n||!(1..=n).contains(&sc)||!(0.5..=6.).contains(&scale){return Err(err("Bad stripe size"))}
 let lut:Vec<f64>=(0..256).map(|i|(i as f64/255.).powf(scale)).collect();let data=&raw[25..];let mut out=vec![0xc0];
 for i in 0..600{
  let start=i*n/600;let end=((i+1)*n/600).max(start+1).min(n);let cols=&data[start*4..end*4];
  let mut bands=[0.;4];for c in cols.chunks_exact(4){for k in 0..4{bands[k]+=lut[c[k]as usize]}}
  for b in &mut bands{*b/=(end-start)as f64}
  let mid=((end-start)/2).max(1)*4;
  bands[3]=[&cols[..mid],&cols[mid..]].iter().filter(|p|!p.is_empty()).map(|p|p.chunks_exact(4).map(|c|lut[c[3]as usize]).sum::<f64>()/(p.len()/4)as f64).fold(0.,f64::max);
  put_pixel(&mut out,[1.8*bands[2],bands[1],bands[0]],bands[3]);
 }
 Ok(out)
}
#[derive(Clone,Copy)]
struct WindowStats{bands:[f64;3],rms:f64}
struct Analyzer{rate:u32,n:usize,buf:Vec<[f32;2]>,fft:std::sync::Arc<dyn rustfft::Fft<f32>>,hann:Vec<f32>,work:Vec<Complex32>,stats:Vec<WindowStats>,samples:u64}
impl Analyzer{
 fn new(rate:u32)->Self{
  let n=((rate as f64*1024./22050.).round()as usize).next_power_of_two().clamp(512,8192);
  let mut p=FftPlanner::new();let fft=p.plan_fft_forward(n);
  let hann=(0..n).map(|i|0.5-0.5*(2.*std::f32::consts::PI*i as f32/(n-1)as f32).cos()).collect();
  Self{rate,n,buf:Vec::with_capacity(n),fft,hann,work:vec![Complex32::new(0.,0.);n],stats:Vec::new(),samples:0}
 }
 fn push(&mut self,l:f32,r:f32){
  self.samples+=1;self.buf.push([l,r]);if self.buf.len()!=self.n{return}
  let mut power=[0.;3];let rms=(self.buf.iter().map(|s|s[0]as f64*s[0]as f64+s[1]as f64*s[1]as f64).sum::<f64>()/(2*self.n)as f64).sqrt();
  for c in 0..2{
   for i in 0..self.n{self.work[i]=Complex32::new(self.buf[i][c]*self.hann[i],0.)}
   self.fft.process(&mut self.work);
   for i in 0..=self.n/2{let f=i as f64*self.rate as f64/self.n as f64;let k=if f<200.{0}else if f<2500.{1}else{2};power[k]+=self.work[i].norm_sqr()as f64;}
  }
  self.stats.push(WindowStats{bands:power.map(f64::sqrt),rms});self.buf.clear()
 }
 fn waveform(self,length:u32)->Result<Vec<u8>>{
  if (self.samples as f64/self.rate as f64-length as f64/1000.).abs()>2.{return Err(err("Local file duration mismatch"))}
  let n=self.stats.len();if n==0{return Err(err("Local file too short"))}
  let mut out=vec![0xc0];
  for i in 0..600{
   let a=i*n/600;let b=((i+1)*n/600).max(a+1).min(n);let seg=&self.stats[a..b];let mut rgb=[0.;3];let mut rms:Vec<_>=seg.iter().map(|s|s.rms).collect();
   for x in seg{for k in 0..3{rgb[k]+=x.bands[k]}}
   for (k,g) in [1.2,1.0,1.7].into_iter().enumerate(){rgb[k]*=g/seg.len()as f64}
   rms.sort_by(f64::total_cmp);let pos=0.75*(rms.len()-1)as f64;let lo=pos.floor()as usize;let hi=pos.ceil()as usize;let amp=(rms[lo]+(rms[hi]-rms[lo])*(pos-lo as f64))*0.22;
   put_pixel(&mut out,rgb,amp);
  }Ok(out)
 }
}
fn fallback_wave(path:&Path,length:u32)->Result<Vec<u8>>{
 if length==0||length>1_800_000{return Err(err("Unsupported overview duration"))}
 let file=File::open(path)?;let mss=MediaSourceStream::new(Box::new(file),Default::default());
 let mut hint=Hint::new();if let Some(s)=path.extension().and_then(|s|s.to_str()){hint.with_extension(s);}
 let probed=symphonia::default::get_probe().format(&hint,mss,&FormatOptions::default(),&MetadataOptions::default()).map_err(|e|err(format!("Audio probe: {e}")))?;
 let mut format=probed.format;
 let track=format.default_track().filter(|t|t.codec_params.codec!=CODEC_TYPE_NULL).ok_or_else(||err("No supported audio track"))?;
 let track_id=track.id;
 let mut decoder=symphonia::default::get_codecs().make(&track.codec_params,&DecoderOptions::default()).map_err(|e|err(format!("Audio decoder: {e}")))?;
 let mut a:Option<Analyzer>=None;
 loop{let packet=match format.next_packet(){Ok(v)=>v,Err(DecodeError::IoError(e)) if e.kind()==std::io::ErrorKind::UnexpectedEof=>break,Err(e)=>return Err(err(format!("Read audio: {e}")))};
 if packet.track_id()!=track_id{continue}
 let decoded=match decoder.decode(&packet){Ok(v)=>v,Err(DecodeError::DecodeError(_))=>continue,Err(e)=>return Err(err(format!("Decode audio: {e}")))};
 let spec=*decoded.spec();let ch=spec.channels.count();if ch==0{continue}
 let this=a.get_or_insert_with(||Analyzer::new(spec.rate));if this.rate!=spec.rate{return Err(err("Audio sample rate changed"))}
 let mut sample=SampleBuffer::<f32>::new(decoded.capacity()as u64,spec);
 sample.copy_interleaved_ref(decoded);
 for frame in sample.samples().chunks_exact(ch){this.push(frame[0],if ch>1{frame[1]}else{frame[0]});if this.samples as f64/this.rate as f64>length as f64/1000.+2.1{return Err(err("Audio exceeds expected duration"))}}
 }
 a.ok_or_else(||err("No decoded audio"))?.waveform(length)
}
fn grid(e:Option<&Entry>,id:&TrackId)->Result<Vec<u8>>{
 let mut bpm=e.map(|e|e.bpm).unwrap_or(0.);let mut markers=e.map(|e|e.markers.clone()).unwrap_or_default();
 let duration=e.map(|e|e.len).unwrap_or(id.len);
 let live=id.grid_bpm_u as f64/1e6;
 let flexible=e.filter(|e|super::tp4()&&e.segments.len()>1).map(|e|&e.segments);
 if let Some(segments)=flexible{markers=segments.iter().map(|x|x.0).collect();bpm=segments[0].1;}
 else if 30.<live&&live<300.{bpm=live;markers=vec![id.grid_offset_us as f64/1000.]}
 else if let Some(e)=e.filter(|e|super::tp4()&&e.segments.len()==1){bpm=e.segments[0].1;}
 let mut beats:Vec<(u8,u32)>=Vec::new();
 if !markers.is_empty()&&30.<bpm&&bpm<300.{
  for (j,&anchor) in markers.iter().enumerate(){
   let step=60000./flexible.and_then(|s|s.get(j)).map(|s|s.1).unwrap_or(bpm);
   if !anchor.is_finite()||anchor.abs()>16_777_215.{continue}
   let lo=if j==0{0.}else{anchor};let hi=markers.get(j+1).copied().unwrap_or(duration as f64+0.001);
   let first=((lo-anchor)/step).ceil()as i64;let last=((hi-anchor)/step).ceil()as i64-1;
   if last-first>65535{return Err(err("Grid too long"))}
   for i in first..=last{let t=(anchor+i as f64*step).round_ties_even();if t>=0.&&t<=duration as f64&&t<=16777215.&&beats.last().is_none_or(|x|t as u32>x.1){beats.push(((i.rem_euclid(4)+1)as u8,t as u32))}}
  }
 }
 if beats.len()>65535{return Err(err("Grid too long"))}
 let mut out=(beats.len()as u16).to_le_bytes().to_vec();for (b,t) in beats{out.push(b);out.extend_from_slice(&t.to_le_bytes()[..3]);}Ok(out)
}
pub(super) fn read_wave(id:&TrackId)->Result<(Vec<u8>,Vec<u8>)>{
 let root=root()?;let entries=candidates(id,&root).unwrap_or_default();let (e,path)=choose(id,&entries);
 let saved=e.as_ref().map(|e|e.audio_id.as_str()).unwrap_or("");
 let mut wave=None;
 for audio in [&id.live_audio_id[..],saved]{if let Some(key)=hashid(audio){if let Ok(w)=native_wave(&root.join("Stripes").join(key)){wave=Some(w);break}}}
 if wave.is_none(){if let Some(p)=path.as_ref(){if let Some(key)=tag_id(p).as_deref().and_then(hashid){if let Ok(w)=native_wave(&root.join("Stripes").join(key)){wave=Some(w)}}}}
 let w=if let Some(w)=wave{println!("Waveform source: native Stripe (Rust)");w}else{
 let p=path.as_ref().ok_or_else(||err("No native Stripe or unambiguous local file path"))?;
 let w=fallback_wave(p,id.len)?;println!("Waveform source: local-file overview (Rust)");w};
 if w.len()!=4201{return Err(err("Invalid wave response"))}Ok((grid(e.as_ref(),id)?,w))
}
pub(super) fn read_art(id:&TrackId)->Result<Vec<u8>>{
 let root=root()?;let entries=candidates(id,&root).unwrap_or_default();let valid=|s:&str|s.len()==32&&s.as_bytes()[..3].iter().all(u8::is_ascii_digit)&&s.as_bytes()[3]==b'/'&&s.as_bytes()[4..].iter().all(|&x|x.is_ascii_uppercase()||(b'0'..=b'5').contains(&x));
 let mut covers=entries.iter().map(|e|e.cover.as_str()).filter(|s|valid(s));let Some(cover)=covers.next()else{return Ok(Vec::new())};if covers.any(|c|c!=cover){return Ok(Vec::new())}
 let base=root.join("Coverart").join(cover);let name=base.file_name().unwrap().to_string_lossy();
 for suff in ["000","001","002"]{
  let p=base.with_file_name(format!("{name}{suff}"));let Ok(raw)=fs::read(p)else{continue};
  if raw.len()<9||raw[0]!=8{continue}
  let w=le32(&raw[1..]).unwrap();let h=le32(&raw[5..]).unwrap();
  if !(1..=1024).contains(&w)||!(1..=1024).contains(&h)||raw.len()!=9+4*w as usize*h as usize{continue}
  let mut rgb=Vec::with_capacity(w as usize*h as usize*3);for c in raw[9..].chunks_exact(4){rgb.extend_from_slice(&[c[2],c[1],c[0]])}
  let image=image::RgbImage::from_raw(w,h,rgb).ok_or_else(||err("Invalid artwork pixels"))?;
  let im=image::DynamicImage::ImageRgb8(image).resize_to_fill(80,80,image::imageops::FilterType::Lanczos3).to_rgb8();
  for quality in [90,80,70,60,50]{
   let mut out=Vec::new();image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out,quality).encode_image(&im).map_err(|e|err(format!("JPEG: {e}")))?;
   if out.len()<=10240{return Ok(out)}
  }
 }
 Ok(Vec::new())
}
fn check_arg(i:usize)->Result<String>{std::env::args().filter(|a|a!="--tp3"&&a!="--tp4").nth(i).ok_or_else(||err("Missing diagnostic argument"))}
pub(super) fn check_file()->Result<()>{
 let path=PathBuf::from(check_arg(2)?);let len=check_arg(3)?.parse::<u32>().map_err(|e|err(e.to_string()))?;
 let start=std::time::Instant::now();let w=fallback_wave(&path,len)?;
 let heights:Vec<_>=w[5..].iter().step_by(7).copied().collect();
 println!("Standalone overview: {} bytes, {} nonzero columns, peak {}, {:.2}s",w.len(),heights.iter().filter(|&&v|v>0).count(),heights.iter().max().unwrap_or(&0),start.elapsed().as_secs_f64());
 Ok(())
}
pub(super) fn check_track()->Result<()>{
 let id=TrackId{title:check_arg(2)?,artist:check_arg(3)?,len:check_arg(4)?.parse::<u32>().map_err(|e|err(e.to_string()))?,live_audio_id:String::new(),live_file_uri:String::new(),grid_bpm_u:0,grid_offset_us:0};
 let start=std::time::Instant::now();let (g,w)=read_wave(&id)?;let a=read_art(&id)?;
 println!("Track data: {} wave bytes, {} grid entries, {} art bytes ({:.2}s), wave FNV {:08x}, grid FNV {:08x}",w.len(),(g.len()-2)/4,a.len(),start.elapsed().as_secs_f64(),super::fnv(&w),super::fnv(&g));Ok(())
}
