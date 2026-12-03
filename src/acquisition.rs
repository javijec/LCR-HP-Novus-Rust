//! Offline acquisition engine. No instrument I/O.
use crate::{dielectric::{calculate, Geometry}, instrument::{LcrMeter, SimulatedLcr}, sweep::frequencies, thermal::{Phase, Point, Profile}};
use std::{fs::{self, File, OpenOptions}, io::{BufWriter, Write}, path::{Path,PathBuf}, sync::atomic::{AtomicBool, Ordering}, thread, time::Duration};
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Mode { Thermal, Frequency }
#[derive(Debug,Clone)]
pub struct Settings {
    pub mode: Mode, pub profile: Profile, pub f_min: f64, pub f_max: f64,
    pub per_decade: u32, pub voltage: f64, pub geometry: Geometry, pub thickness: f64,
    pub output: PathBuf, pub delay_ms: u64,
}
impl Default for Settings {
    fn default() -> Self {
        Self {mode:Mode::Thermal,profile:Profile{minimum_c:25.,maximum_c:500.,step_c:5.,heating_c_min:1.,cooling_c_min:1.,hold_min:10.},
        f_min:100.,f_max:1e6,per_decade:4,voltage:1.,geometry:Geometry::Circular{diameter_mm:10.},thickness:1.,
        output:PathBuf::from("mediciones"),delay_ms:40}
    }
}
pub struct Plan { pub points:Vec<Point>, pub frequencies:Vec<f64> }
impl Settings {
    pub fn plan(&self)->Result<Plan,String> {
        self.geometry.area_m2()?;
        if !self.thickness.is_finite() || self.thickness<=0. {return Err("Espesor inválido".into());}
        if !self.voltage.is_finite() || self.voltage<=0. || self.voltage>20. {return Err("Tensión simulada: debe ser mayor que 0 y hasta 20 V".into());}
        if self.f_min<20. || self.f_max>1e6 || self.per_decade>100 {return Err("Rango: 20 Hz–1 MHz; hasta 100 intervalos/década".into());}
        if self.output.as_os_str().is_empty() || self.delay_ms>5000 {return Err("Carpeta o demora inválida".into());}
        let frequencies=frequencies(self.f_min,self.f_max,self.per_decade)?;
        let points=match self.mode {Mode::Thermal=>self.profile.points()?,Mode::Frequency=>vec![Point{phase:Phase::Hold,temperature_c:self.profile.minimum_c,elapsed_min:0.}]};
        if points.iter().any(|p| !(-100.0..=1500.0).contains(&p.temperature_c)) {return Err("Rango simulado: -100 a 1500 °C".into());}
        if points.len().checked_mul(frequencies.len()).filter(|&n|n<=100_000).is_none() {return Err("Máximo 100000 registros por ensayo".into());}
        Ok(Plan{points,frequencies})
    }
}
#[derive(Debug,Clone,Copy)]
pub struct Reading {pub frequency:f64,pub cp:f64,pub tan_delta:f64,pub epsilon_real:f64,pub epsilon_loss:f64}
#[derive(Debug,Clone)]
pub struct Sweep {pub point:Point,pub setpoint:f64,pub power:f64,pub readings:Vec<Reading>}
#[derive(Debug)]
pub struct Summary {pub directory:PathBuf,pub sweeps:usize,pub rows:usize,pub cancelled:bool}
fn new_directory(root:&Path)->std::io::Result<PathBuf> {
    fs::create_dir_all(root)?;
    let stamp=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis();
    for i in 0..1000 {
        let dir=root.join(format!("sim-{stamp}-{i}"));
        match fs::create_dir(&dir){Ok(())=>return Ok(dir),Err(e) if e.kind()==std::io::ErrorKind::AlreadyExists=>continue,Err(e)=>return Err(e)}
    }
    Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists,"Carpeta no disponible"))
}
fn writer(dir:&Path,name:&str)->std::io::Result<BufWriter<File>> {
    Ok(BufWriter::new(OpenOptions::new().create_new(true).write(true).open(dir.join(name))?))
}
pub fn run(s:Settings,cancel:&AtomicBool,mut on_sweep:impl FnMut(Sweep))->Result<Summary,String>{
    let plan=s.plan()?;
    let dir=new_directory(&s.output).map_err(|e|e.to_string())?;
    let result=acquire(&s,plan,&dir,cancel,&mut on_sweep);
    let status=match &result {Ok(r)=>format!("{}\nsweeps={}\nrows={}\n",if r.cancelled{"CANCELLED"}else{"COMPLETED"},r.sweeps,r.rows),Err(e)=>format!("FAILED\n{e}\n")};
    fs::write(dir.join("estado.txt"),status).map_err(|e|format!("{}: {e}",dir.display()))?;
    result.map_err(|e|format!("{}: {e}",dir.display()))
}
fn acquire(s:&Settings,plan:Plan,dir:&Path,cancel:&AtomicBool,on_sweep:&mut impl FnMut(Sweep))->Result<Summary,Box<dyn std::error::Error>>{
    fs::write(dir.join("configuracion.txt"),format!("SIMULATION ONLY\nModelo sintético. Tensión como metadato. Potencia y setpoint sintéticos.\n{s:#?}"))?;
    let mut raw=writer(dir,"original.csv")?;
    let mut converted=writer(dir,"convertido.csv")?;
    writeln!(raw,"source,phase,elapsed_min,temperature_c,setpoint_c,power_percent,frequency_hz,voltage_v,capacitance_f,tan_delta")?;
    writeln!(converted,"source,phase,elapsed_min,temperature_c,setpoint_c,power_percent,frequency_hz,voltage_v,epsilon_real,tan_delta,epsilon_loss")?;
    raw.flush()?;converted.flush()?;
    let mut meter=SimulatedLcr;
    let mut result=Summary{directory:dir.to_owned(),sweeps:0,rows:0,cancelled:false};
    let total=plan.points.len();
    for point in plan.points {
        if cancel.load(Ordering::Relaxed){result.cancelled=true;break;}
        let power=match point.phase{Phase::Heating=>60.,Phase::Hold=>15.,Phase::Cooling=>0.};
        let mut readings=Vec::with_capacity(plan.frequencies.len());
        for &frequency in &plan.frequencies {
            let m=meter.measure(frequency)?;
            let peak=(-((point.temperature_c-250.)/75.).powi(2)).exp();
            let cp=m.capacitance_f*(1.+1.5*peak);
            let d=calculate(s.geometry,s.thickness,cp,m.tan_delta*(1.+2.*peak)*(1.+0.04*(frequency/1000.).log10().abs()))?;
            readings.push(Reading{frequency,cp,tan_delta:d.tan_delta,epsilon_real:d.epsilon_real,epsilon_loss:d.epsilon_loss});
        }
        if cancel.load(Ordering::Relaxed){result.cancelled=true;break;}
        for r in &readings {
            let prefix=format!("SIMULATION,{},{:.6},{:.6},{:.6},{:.6},{:.12e},{:.6}",point.phase.label(),point.elapsed_min,point.temperature_c,point.temperature_c,power,r.frequency,s.voltage);
            writeln!(raw,"{prefix},{:.12e},{:.12e}",r.cp,r.tan_delta)?;
            writeln!(converted,"{prefix},{:.12e},{:.12e},{:.12e}",r.epsilon_real,r.tan_delta,r.epsilon_loss)?;
        }
        raw.flush()?;converted.flush()?;
        result.sweeps+=1;result.rows+=readings.len();
        on_sweep(Sweep{point,setpoint:point.temperature_c,power,readings});
        if result.sweeps<total {
            let mut delay=s.delay_ms;
            while delay>0 && !cancel.load(Ordering::Relaxed){let dt=delay.min(20);thread::sleep(Duration::from_millis(dt));delay-=dt;}
        }
    }
    Ok(result)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn small()->Settings {
        let mut s=Settings::default();s.profile.maximum_c=30.;s.profile.step_c=5.;s.f_max=1000.;s.delay_ms=0;
        s.output=std::env::temp_dir().join(format!("lcr-{}-{:?}",std::process::id(),std::thread::current().id()));s
    }
    #[test]fn invalid(){let mut s=small();assert!(s.plan().is_ok());s.thickness=0.;assert!(s.plan().is_err());}
    #[test]fn cancel_and_csv(){
        let s=small();let stop=AtomicBool::new(false);
        let r=run(s.clone(),&stop,|_|stop.store(true,Ordering::Relaxed)).unwrap();
        assert!(r.cancelled);assert_eq!(r.sweeps,1);assert_eq!(r.rows,5);
        let raw=fs::read_to_string(r.directory.join("original.csv")).unwrap();
        let converted=fs::read_to_string(r.directory.join("convertido.csv")).unwrap();
        assert_eq!(raw.lines().count(),6);assert_eq!(converted.lines().count(),6);
        assert!(raw.lines().all(|l|l.split(',').count()==10));assert!(converted.lines().all(|l|l.split(',').count()==11));
        assert!(fs::read_to_string(r.directory.join("estado.txt")).unwrap().starts_with("CANCELLED"));
        fs::remove_dir_all(s.output).unwrap();
    }
    #[test]fn frequency_only(){
        let mut s=small();s.mode=Mode::Frequency;
        let r=run(s.clone(),&AtomicBool::new(false),|_|{}).unwrap();assert_eq!(r.sweeps,1);assert_eq!(r.rows,5);assert!(!r.cancelled);
        fs::remove_dir_all(s.output).unwrap();
    }
}
