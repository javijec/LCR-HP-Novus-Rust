//! Local profiles, archived simulations and portable exports. No instrument I/O.
use crate::{acquisition::{Mode,Reading,Settings,Sweep},dielectric::Geometry,thermal::{Phase,Point}};
use std::{collections::BTreeMap,fs::{self,File,OpenOptions},io::{BufRead,BufReader,Write},path::{Path,PathBuf}};
pub type Result<T> = std::result::Result<T,String>;
fn io<T>(r:std::io::Result<T>)->Result<T>{r.map_err(|e|e.to_string())}
fn fresh(path:&Path)->Result<File>{io(OpenOptions::new().write(true).create_new(true).open(path))}
pub fn save_profile(path:&Path,s:&Settings)->Result<()> {
    s.plan()?;
    let output=s.output.to_str().ok_or("Ruta no UTF-8")?;
    if output.contains('\n')||output.contains('\r'){return Err("Ruta inválida".into());}
    let (shape,a,b)=match s.geometry{Geometry::Circular{diameter_mm}=>("circle",diameter_mm,0.),Geometry::Rectangular{side1_mm,side2_mm}=>("rectangle",side1_mm,side2_mm),Geometry::Other{area_mm2}=>("custom",area_mm2,0.)};
    let mut file=fresh(path)?;
    io(writeln!(file,"LCR_PROFILE_1\nmode={}\nt_min={}\nt_max={}\nstep={}\nheat={}\ncool={}\nhold={}\nf_min={}\nf_max={}\nper_decade={}\nvoltage={}\nshape={shape}\na={a}\nb={b}\nthickness={}\ndelay={}\noutput={output}",if s.mode==Mode::Thermal{"thermal"}else{"frequency"},s.profile.minimum_c,s.profile.maximum_c,s.profile.step_c,s.profile.heating_c_min,s.profile.cooling_c_min,s.profile.hold_min,s.f_min,s.f_max,s.per_decade,s.voltage,s.thickness,s.delay_ms))?;
    io(file.flush())
}
pub fn load_profile(path:&Path)->Result<Settings>{
    if io(fs::metadata(path))?.len()>65536{return Err("Perfil demasiado grande".into());}
    let text=io(fs::read_to_string(path))?;
    let mut lines=text.lines();
    if lines.next()!=Some("LCR_PROFILE_1"){return Err("Formato de perfil desconocido".into());}
    let mut map=BTreeMap::new();
    for l in lines{let(k,v)=l.split_once('=').ok_or("Línea inválida")?;if map.insert(k,v).is_some(){return Err("Clave repetida".into());}}
    let get=|k:&str|map.get(k).copied().ok_or_else(||format!("Falta {k}"));
    let n=|k:&str|->Result<f64>{get(k)?.parse().map_err(|_|format!("Valor inválido: {k}"))};
    let mut s=Settings::default();
    s.mode=match get("mode")?{"thermal"=>Mode::Thermal,"frequency"=>Mode::Frequency,_=>return Err("Modo desconocido".into())};
    s.profile.minimum_c=n("t_min")?;s.profile.maximum_c=n("t_max")?;s.profile.step_c=n("step")?;
    s.profile.heating_c_min=n("heat")?;s.profile.cooling_c_min=n("cool")?;s.profile.hold_min=n("hold")?;
    s.f_min=n("f_min")?;s.f_max=n("f_max")?;s.per_decade=get("per_decade")?.parse().map_err(|_|"Intervalos inválidos")?;
    s.voltage=n("voltage")?;s.thickness=n("thickness")?;s.delay_ms=get("delay")?.parse().map_err(|_|"Demora inválida")?;
    s.geometry=match get("shape")?{"circle"=>Geometry::Circular{diameter_mm:n("a")?},"rectangle"=>Geometry::Rectangular{side1_mm:n("a")?,side2_mm:n("b")?},"custom"=>Geometry::Other{area_mm2:n("a")?},_=>return Err("Geometría desconocida".into())};
    s.output=PathBuf::from(get("output")?);s.plan()?;Ok(s)
}
pub fn archives(root:&Path)->Result<Vec<PathBuf>>{
    let mut dirs=vec![];
    for e in io(fs::read_dir(root))?{let e=io(e)?;let p=e.path();if p.is_dir()&&p.join("convertido.csv").is_file()&&p.join("original.csv").is_file(){dirs.push(p);}}
    dirs.sort();dirs.reverse();Ok(dirs)
}
#[derive(Debug)]
pub struct Archive{pub sweeps:Vec<Sweep>,pub frequencies:Vec<f64>,pub status:String}
fn number(x:&str)->Result<f64>{let v:f64=x.parse().map_err(|_|"Número CSV inválido")?;if !v.is_finite(){return Err("Número CSV no finito".into());}Ok(v)}
pub fn load_archive(dir:&Path)->Result<Archive>{
    let raw=dir.join("original.csv");let converted=dir.join("convertido.csv");
    for p in [&raw,&converted]{if io(fs::metadata(p))?.len()>64*1024*1024{return Err("Archivo demasiado grande".into());}}
    let mut a=BufReader::new(io(File::open(raw))?).lines();
    let mut b=BufReader::new(io(File::open(converted))?).lines();
    let ha=io(a.next().ok_or("CSV vacío")?)?;let hb=io(b.next().ok_or("CSV vacío")?)?;
    let modern=ha=="source,phase,elapsed_min,temperature_c,setpoint_c,power_percent,frequency_hz,voltage_v,capacitance_f,tan_delta"
    &&hb=="source,phase,elapsed_min,temperature_c,setpoint_c,power_percent,frequency_hz,voltage_v,epsilon_real,tan_delta,epsilon_loss";
    let legacy=ha=="source,phase,elapsed_min,temperature_c,frequency_hz,capacitance_f,tan_delta"
    &&hb=="source,phase,elapsed_min,temperature_c,frequency_hz,epsilon_real,tan_delta,epsilon_loss";
    if !modern&&!legacy{return Err("Solo CSV de simulaciones térmicas v0.2+ y GUI".into());}
    let mut sweeps:Vec<Sweep>=vec![];let mut rows=0;
    loop{
        let (ra,rb)=match(a.next(),b.next()){(None,None)=>break,(Some(a),Some(b))=>(io(a)?,io(b)?),_=>return Err("CSV original y convertido tienen longitudes distintas".into())};
        rows+=1;if rows>100_000{return Err("Demasiados registros".into());}
        let a:Vec<_>=ra.split(',').collect();let b:Vec<_>=rb.split(',').collect();let k=if modern{8}else{5};
        if a.len()!=k+2||b.len()!=k+3||a[..k]!=b[..k]||a[0]!="SIMULATION"{return Err("CSV incoherente o no simulado".into());}
        let phase=match a[1]{"heating"=>Phase::Heating,"hold"=>Phase::Hold,"cooling"=>Phase::Cooling,_=>return Err("Etapa desconocida".into())};
        let point=Point{phase,elapsed_min:number(a[2])?,temperature_c:number(a[3])?};
        let frequency=number(a[k- if modern{2}else{1}])?;
        let cp=number(a[k])?;let tan_delta=number(b[k+1])?;
        if frequency<=0.||cp<=0.||number(a[k+1])?!=tan_delta{return Err("Datos LCR incoherentes".into());}
        let reading=Reading{frequency,cp,tan_delta,epsilon_real:number(b[k])?,epsilon_loss:number(b[k+2])?};
        let setpoint=if modern{number(a[4])?}else{point.temperature_c};
        let power=if modern{number(a[5])?}else{match phase{Phase::Heating=>60.,Phase::Hold=>15.,Phase::Cooling=>0.}};
        let same=sweeps.last().map(|s|s.point.phase==phase&&s.point.elapsed_min==point.elapsed_min&&s.point.temperature_c==point.temperature_c).unwrap_or(false);
        if !same{sweeps.push(Sweep{point,setpoint,power,readings:vec![]});}
        let s=sweeps.last_mut().unwrap();
        if s.setpoint!=setpoint||s.power!=power||s.readings.last().is_some_and(|r|r.frequency>=frequency){return Err("Barrido incoherente".into());}
        s.readings.push(reading);
    }
    let frequencies:Vec<f64>=sweeps.first().ok_or("No hay barridos guardados")?.readings.iter().map(|r|r.frequency).collect();
    if sweeps.iter().any(|s|s.readings.len()!=frequencies.len()||s.readings.iter().zip(&frequencies).any(|(r,f)|r.frequency!=*f)){return Err("Barridos incompletos o frecuencias distintas".into());}
    let status=fs::read_to_string(dir.join("estado.txt")).unwrap_or_else(|_|"SIN ESTADO (archivo antiguo o interrumpido)".into());
    Ok(Archive{sweeps,frequencies,status})
}
pub fn export_csv(src:&Path,dst:&Path)->Result<()>{
    let mut source=io(File::open(src))?;let mut target=fresh(dst)?;
    io(std::io::copy(&mut source,&mut target))?;io(target.flush())
}
/// Experimental single-segment tab-delimited LVM; not a byte-for-byte LabVIEW export.
pub fn export_lvm(path:&Path,sweeps:&[Sweep])->Result<()>{
    let rows:usize=sweeps.iter().map(|s|s.readings.len()).sum();if rows==0{return Err("Sin datos".into());}
    let mut f=fresh(path)?;
    io(writeln!(f,"LabVIEW Measurement\t\nWriter_Version\t2\nReader_Version\t2\nSeparator\tTab\nDecimal_Separator\t.\nMulti_Headings\tNo\nX_Columns\tOne\nTime_Pref\tRelative\nOperator\tLCR Studio SIMULATION\n***End_of_Header***\n\nChannels\t5\nSamples\t{rows}\t{rows}\t{rows}\t{rows}\t{rows}\nX_Dimension\tTime\tTime\tTime\tTime\tTime\nX0\t0\t0\t0\t0\t0\nDelta_X\t1\t1\t1\t1\t1\n***End_of_Header***\nX_Value\tTemperature_C\tFrequency_Hz\tEpsilon_real\tTan_delta\tEpsilon_loss\tComment"))?;
    for s in sweeps{for r in &s.readings{io(writeln!(f,"{:.9}\t{:.9}\t{:.12e}\t{:.12e}\t{:.12e}\t{:.12e}\tSIMULATION",s.point.elapsed_min*60.,s.point.temperature_c,r.frequency,r.epsilon_real,r.tan_delta,r.epsilon_loss))?;}}
    io(f.flush())
}
#[derive(Clone,Debug)]
pub struct Series{pub label:String,pub color:[u8;3],pub points:Vec<[f64;2]>}
pub fn export_svg(path:&Path,title:&str,x_label:&str,y_label:&str,series:&[Series])->Result<()>{
    let points=series.iter().flat_map(|s|s.points.iter()).filter(|p|p[0].is_finite()&&p[1].is_finite());
    let bounds=points.fold(None,|b:Option<[f64;4]>,p|Some(match b{None=>[p[0],p[0],p[1],p[1]],Some(b)=>[b[0].min(p[0]),b[1].max(p[0]),b[2].min(p[1]),b[3].max(p[1])]})).ok_or("Sin puntos")?;
    let [mut xmin,mut xmax,mut ymin,mut ymax]=bounds;
    if xmin==xmax{let d=xmin.abs().max(1.)*0.05;xmin-=d;xmax+=d;}
    if ymin==ymax{let d=ymin.abs().max(1e-12)*0.05;ymin-=d;ymax+=d;}
    if !(xmax-xmin).is_finite()||!(ymax-ymin).is_finite(){return Err("Rango demasiado grande".into());}
    let esc=|s:&str|s.replace('&',"&amp;").replace('<',"&lt;").replace('>',"&gt;").replace('"',"&quot;");
    let height=560+series.len()*20;
    let mut f=fresh(path)?;
    io(writeln!(f,"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"1000\" height=\"{height}\" viewBox=\"0 0 1000 {height}\"><rect width=\"100%\" height=\"100%\" fill=\"white\"/><g font-family=\"sans-serif\" fill=\"#172331\"><text x=\"90\" y=\"35\" font-size=\"24\">{}</text><text x=\"90\" y=\"60\" font-size=\"14\">SIMULACIÓN — no experimental</text>",esc(title)))?;
    for i in 0..=5{let t=i as f64/5.;let x=90.+870.*t;let y=490.-400.*t;
        io(writeln!(f,"<path d=\"M{x} 90V490 M90 {y}H960\" stroke=\"#dce3ea\" fill=\"none\"/><text x=\"{x}\" y=\"510\" font-size=\"12\" text-anchor=\"middle\">{:.4e}</text><text x=\"82\" y=\"{y}\" font-size=\"12\" text-anchor=\"end\">{:.4e}</text>",xmin+(xmax-xmin)*t,ymin+(ymax-ymin)*t))?;}
    io(writeln!(f,"<path d=\"M90 90V490H960\" fill=\"none\" stroke=\"#172331\"/><text x=\"525\" y=\"540\" text-anchor=\"middle\">{}</text><text x=\"17\" y=\"290\" text-anchor=\"middle\" transform=\"rotate(-90 17 290)\">{}</text>",esc(x_label),esc(y_label)))?;
    for(i,s)in series.iter().enumerate(){let [r,g,b]=s.color;let color=format!("#{r:02x}{g:02x}{b:02x}");let coords:Vec<_>=s.points.iter().filter(|p|p[0].is_finite()&&p[1].is_finite()).map(|p|(90.+870.*(p[0]-xmin)/(xmax-xmin),490.-400.*(p[1]-ymin)/(ymax-ymin))).collect();
        let poly=coords.iter().map(|(x,y)|format!("{x:.3},{y:.3}")).collect::<Vec<_>>().join(" ");
        io(writeln!(f,"<polyline points=\"{poly}\" fill=\"none\" stroke=\"{color}\" stroke-width=\"1.8\"/>"))?;
        if coords.len()==1{let(x,y)=coords[0];io(writeln!(f,"<circle cx=\"{x}\" cy=\"{y}\" r=\"3\" fill=\"{color}\"/>"))?;}
        let y=558+i*20;io(writeln!(f,"<path d=\"M90 {y}h20\" stroke=\"{color}\" stroke-width=\"3\"/><text x=\"120\" y=\"{}\" font-size=\"13\">{}</text>",y+4,esc(&s.label)))?;
    }
    io(writeln!(f,"</g></svg>"))?;io(f.flush())
}
#[cfg(test)]
mod tests{
    use super::*;
    use std::sync::atomic::AtomicBool;
    #[test]fn roundtrip(){
        let root=std::env::temp_dir().join(format!("lcr-storage-{}-{:?}",std::process::id(),std::thread::current().id()));
        fs::create_dir_all(&root).unwrap();
        let mut s=Settings::default();s.output=root.clone();s.mode=Mode::Frequency;s.delay_ms=0;s.geometry=Geometry::Other{area_mm2:25.};
        let path=root.join("test.profile");save_profile(&path,&s).unwrap();assert!(save_profile(&path,&s).is_err());
        let loaded=load_profile(&path).unwrap();assert_eq!(loaded.mode,Mode::Frequency);assert_eq!(loaded.geometry.area_m2().unwrap(),s.geometry.area_m2().unwrap());
        let run=crate::acquisition::run(loaded,&AtomicBool::new(false),|_|{}).unwrap();let a=load_archive(&run.directory).unwrap();
        assert_eq!(a.sweeps.len(),1);assert_eq!(a.frequencies.len(),run.rows);
        export_lvm(&root.join("test.lvm"),&a.sweeps).unwrap();
        export_svg(&root.join("test.svg"),"A & B","x","y",&[Series{label:"test".into(),color:[0,90,180],points:vec![[1.,2.],[2.,3.]]}]).unwrap();
        assert!(fs::read_to_string(root.join("test.svg")).unwrap().contains("A &amp; B"));
        fs::remove_dir_all(root).unwrap();
    }
}
