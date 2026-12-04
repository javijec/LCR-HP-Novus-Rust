//! Experimental real acquisition. Oven is controlled externally; this module never writes Modbus.
use crate::{acquisition::Settings,dielectric::calculate,hardware::{HpSession,N1200Monitor,SerialConfig,N1200Sample}};
use std::{fs::{self,OpenOptions},io::{BufWriter,Write},path::PathBuf,sync::atomic::{AtomicBool,Ordering},time::{Duration,Instant}};
#[derive(Clone,Debug)]
pub struct Config{pub settings:Settings,pub resource:String,pub novus:Option<SerialConfig>,pub temperature_step:f64,pub minimum_c:f64,pub maximum_c:f64,pub max_sweeps:usize,pub max_minutes:f64}
#[derive(Clone,Copy,Debug)]
pub struct Data{pub sweep:usize,pub elapsed_s:f64,pub requested_hz:f64,pub frequency_hz:f64,pub voltage_v:f64,pub before:Option<f64>,pub after:Option<f64>,pub cp:f64,pub tan_delta:f64,pub epsilon_real:f64,pub epsilon_loss:f64}
#[derive(Debug)]pub struct Outcome{pub path:PathBuf,pub rows:usize,pub stopped:bool}
impl Config{
    pub fn validate(&self)->Result<Vec<f64>,String>{
        // Hardware runs are bounded by max_sweeps, not the simulated thermal cycle.
        let mut spectral=self.settings.clone();spectral.mode=crate::acquisition::Mode::Frequency;
        let plan=spectral.plan()?;
        if !(0.005..=2.).contains(&self.settings.voltage)||self.resource.trim().is_empty(){return Err("VISA o límite de excitación inválidos (5 mV–2 V)".into());}
        if self.max_sweeps==0||self.max_sweeps>10000||plan.frequencies.len().checked_mul(self.max_sweeps).map_or(true,|n|n>100000){return Err("Límite de barridos/registros inválido".into());}
        if !self.max_minutes.is_finite()||!(0.1..=1440.).contains(&self.max_minutes){return Err("Duración máxima: 0,1–1440 min".into());}
        if self.novus.is_some()&&(!self.minimum_c.is_finite()||!self.maximum_c.is_finite()||self.minimum_c>=self.maximum_c||!self.temperature_step.is_finite()||self.temperature_step<=0.){return Err("Límites térmicos o paso inválidos".into());}
        Ok(plan.frequencies)
    }
}
fn check_sample(s:N1200Sample,c:&Config)->Result<f64,String>{
    if s.pv_fault()||!s.celsius||!s.pv.is_finite()||s.pv<c.minimum_c||s.pv>c.maximum_c{return Err(format!("PV no válida o fuera de límites: {}. Se detiene la adquisición, NO el horno.",s.pv));}Ok(s.pv)
}
fn sample(n:&mut Option<N1200Monitor>,c:&Config)->Result<Option<N1200Sample>,String>{
    match n{Some(n)=>{let s=n.sample()?;check_sample(s,c)?;Ok(Some(s))},None=>Ok(None)}
}
pub fn run(c:Config,stop:&AtomicBool,mut emit:impl FnMut(Data))->Result<Outcome,String>{
    let freqs=c.validate()?;
    if stop.load(Ordering::Relaxed){return Err("Cancelado antes de iniciar".into());}
    let mut hp=HpSession::open(&c.resource)?;
    let mut novus=match &c.novus{Some(s)=>Some(N1200Monitor::open(s)?),None=>None};
    sample(&mut novus,&c)?;
    let stamp=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|e|e.to_string())?.as_millis();
    fs::create_dir_all(&c.settings.output).map_err(|e|e.to_string())?;
    let dir=c.settings.output.join(format!("real-{stamp}"));
    fs::create_dir(&dir).map_err(|e|e.to_string())?;
    let result=(||->Result<Outcome,Box<dyn std::error::Error>>{
        fs::write(dir.join("configuracion.txt"),format!("REAL EXPERIMENTAL / DRIVER NOT HARDWARE VALIDATED\nNo oven commands. Temperature before/after LCR, no interpolation.\n{c:#?}"))?;
        let mut raw=BufWriter::new(OpenOptions::new().write(true).create_new(true).open(dir.join("original.csv"))?);
        let mut converted=BufWriter::new(OpenOptions::new().write(true).create_new(true).open(dir.join("convertido.csv"))?);
        let header="source,sweep,elapsed_s,requested_hz,frequency_hz,voltage_v,pv_before_c,pv_after_c,sp_raw_before,mv_percent_before,program_before,segment_before";
        writeln!(raw,"{header},cp_f,tan_delta")?;writeln!(converted,"{header},epsilon_real,tan_delta,epsilon_loss")?;
        raw.flush()?;converted.flush()?;
        let start=Instant::now();let mut previous:Option<f64>=None;let mut rows=0;let mut stopped=false;
        let expired=||start.elapsed().as_secs_f64()>=c.max_minutes*60.;
        'outer:for sweep in 1..=c.max_sweeps{
            loop{
                if stop.load(Ordering::Relaxed)||expired(){stopped=true;break 'outer;}
                let now=sample(&mut novus,&c)?.map(|s|s.pv);
                if previous.zip(now).map_or(true,|(a,b)|(b-a).abs()>=c.temperature_step){previous=now;break;}
                std::thread::sleep(Duration::from_millis(250));
            }
            for &f in &freqs{
                if stop.load(Ordering::Relaxed)||expired(){stopped=true;break 'outer;}
                let before=sample(&mut novus,&c)?;
                let reading=hp.point(f,c.settings.voltage)?;
                let after=sample(&mut novus,&c)?;
                let d=calculate(c.settings.geometry,c.settings.thickness,reading.capacitance_f,reading.tan_delta)?;
                let elapsed=start.elapsed().as_secs_f64();
                let pv_before=before.map(|s|s.pv);let pv_after=after.map(|s|s.pv);
                let fmt=|v:Option<f64>|v.map(|x|format!("{x:.6}")).unwrap_or_default();
                let sp=before.map(|s|s.sp_raw.to_string()).unwrap_or_default();
                let mv=fmt(before.map(|s|s.power));let program=before.map(|s|s.program.to_string()).unwrap_or_default();let segment=before.map(|s|s.segment.to_string()).unwrap_or_default();
                let prefix=format!("REAL,{sweep},{elapsed:.6},{f:.9e},{:.9e},{:.6},{},{},{sp},{mv},{program},{segment}",reading.frequency_hz,reading.voltage_v,fmt(pv_before),fmt(pv_after));
                writeln!(raw,"{prefix},{:.12e},{:.12e}",reading.capacitance_f,reading.tan_delta)?;
                writeln!(converted,"{prefix},{:.12e},{:.12e},{:.12e}",d.epsilon_real,d.tan_delta,d.epsilon_loss)?;
                raw.flush()?;converted.flush()?;rows+=1;
                emit(Data{sweep,elapsed_s:elapsed,requested_hz:f,frequency_hz:reading.frequency_hz,voltage_v:reading.voltage_v,before:pv_before,after:pv_after,cp:reading.capacitance_f,tan_delta:reading.tan_delta,epsilon_real:d.epsilon_real,epsilon_loss:d.epsilon_loss});
            }
            if c.novus.is_none(){break;}
        }
        Ok(Outcome{path:dir.clone(),rows,stopped})
    })();
    let status=match &result{Ok(r)=>format!("{}\nrows={}\n",if r.stopped{"STOPPED"}else{"COMPLETED"},r.rows),Err(e)=>format!("FAILED\n{e}\n")};
    fs::write(dir.join("estado.txt"),status).map_err(|e|format!("{}: {e}",dir.display()))?;
    result.map_err(|e|format!("{}: {e}; adquisición detenida, horno NO controlado.",dir.display()))
}
#[cfg(test)]mod tests{
    use super::*;
    #[test]fn real_thermal_ignores_virtual_cycle_limit(){
        let mut settings=Settings::default();settings.profile.maximum_c=500.;settings.profile.step_c=2.;settings.per_decade=100;
        assert!(settings.plan().is_err());
        let c=Config{settings,resource:"GPIB0::17::INSTR".into(),novus:Some(SerialConfig{port:"COM3".into(),baud:19200,parity:crate::hardware::Parity::Even,stop_bits:1,slave:1}),temperature_step:2.,minimum_c:25.,maximum_c:500.,max_sweeps:150,max_minutes:240.};
        assert_eq!(c.validate().unwrap().len(),401);
        let mut excessive=c;excessive.max_sweeps=250;assert!(excessive.validate().is_err());
    }
    #[test]fn validates(){let mut c=Config{settings:Settings::default(),resource:"GPIB0::17::INSTR".into(),novus:None,temperature_step:1.,minimum_c:20.,maximum_c:500.,max_sweeps:1,max_minutes:10.};assert!(c.validate().is_ok());c.settings.voltage=3.;assert!(c.validate().is_err());}
}
