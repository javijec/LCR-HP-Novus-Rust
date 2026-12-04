//! Hardware diagnostics: HP VISA (Windows), Modbus RTU (read holding register only).
use std::{io::{Read,Write},time::Duration};
type Result<T>=std::result::Result<T,String>;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Parity{None,Even,Odd}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct SerialConfig{pub port:String,pub baud:u32,pub parity:Parity,pub stop_bits:u8,pub slave:u8}
pub fn ports()->Result<Vec<String>>{
    serialport::available_ports().map(|p|p.into_iter().map(|x|x.port_name).collect()).map_err(|e|e.to_string())
}
fn crc(bytes:&[u8])->u16{
    let mut crc=0xffffu16;
    for b in bytes{crc^=u16::from(*b);for _ in 0..8{crc=if crc&1!=0{(crc>>1)^0xa001}else{crc>>1};}}
    crc
}
fn request_many(slave:u8,address:u16,count:u16)->[u8;8]{
    let [hi,lo]=address.to_be_bytes();let [ch,cl]=count.to_be_bytes();let mut data=[slave,3,hi,lo,ch,cl,0,0];
    let sum=crc(&data[..6]).to_le_bytes();data[6..].copy_from_slice(&sum);data
}
#[cfg(test)]
fn request(slave:u8,address:u16)->[u8;8]{request_many(slave,address,1)}
fn decode_many(slave:u8,count:u16,frame:&[u8])->Result<Vec<u16>>{
    if !(1..=125).contains(&count)||frame.len()<5{return Err("Trama Modbus corta o cantidad inválida".into());}
    let n=frame.len();if crc(&frame[..n-2])!=u16::from_le_bytes([frame[n-2],frame[n-1]]){return Err("CRC Modbus incorrecto".into());}
    if frame[0]!=slave{return Err("Dirección de esclavo inesperada".into());}
    if frame[1]==0x83&&n==5{return Err(format!("Excepción Modbus 0x{:02X}",frame[2]));}
    let bytes=usize::from(count)*2;
    if frame[1]!=3||usize::from(frame[2])!=bytes||n!=bytes+5{return Err("Respuesta FC03 inesperada".into());}
    Ok(frame[3..n-2].chunks_exact(2).map(|p|u16::from_be_bytes([p[0],p[1]])).collect())
}
#[cfg(test)]
fn decode(slave:u8,frame:&[u8])->Result<u16>{Ok(decode_many(slave,1,frame)?[0])}
fn open_serial(config:&SerialConfig)->Result<Box<dyn serialport::SerialPort>>{
    if !(1..=247).contains(&config.slave)||config.port.trim().is_empty()||!matches!(config.baud,1200|2400|4800|9600|19200|38400|57600|115200)||!matches!(config.stop_bits,1|2){return Err("Parámetros serie inválidos".into());}
    let parity=match config.parity{Parity::None=>serialport::Parity::None,Parity::Even=>serialport::Parity::Even,Parity::Odd=>serialport::Parity::Odd};
    let stop=if config.stop_bits==1{serialport::StopBits::One}else{serialport::StopBits::Two};
    serialport::new(config.port.trim(),config.baud).data_bits(serialport::DataBits::Eight).parity(parity).stop_bits(stop).flow_control(serialport::FlowControl::None).timeout(Duration::from_millis(1500)).open().map_err(|e|format!("No se pudo abrir {}: {e}",config.port))
}
fn read_many(port:&mut dyn serialport::SerialPort,slave:u8,address:u16,count:u16)->Result<Vec<u16>>{
    if !(1..=125).contains(&count)||address.checked_add(count-1).is_none(){return Err("Rango Modbus inválido".into());}
    // 40 ms covers RTU silence even at 1200 bps. No broadcast or write functions.
    std::thread::sleep(Duration::from_millis(40));
    port.clear(serialport::ClearBuffer::Input).map_err(|e|e.to_string())?;
    port.write_all(&request_many(slave,address,count)).map_err(|e|format!("Error de transmisión FC03: {e}"))?;
    let mut head=[0u8;3];port.read_exact(&mut head).map_err(|e|format!("Sin respuesta Modbus válida: {e}"))?;
    let len=if head[1]==0x83{5}else if head[1]==3&&u16::from(head[2])==count*2{usize::from(head[2])+5}else{return Err(format!("Cabecera inesperada: {head:02X?}"));};
    let mut frame=vec![0u8;len];frame[..3].copy_from_slice(&head);
    port.read_exact(&mut frame[3..]).map_err(|e|format!("Respuesta incompleta: {e}"))?;
    decode_many(slave,count,&frame)
}
pub fn read_register(config:&SerialConfig,address:u16)->Result<u16>{
    let mut port=open_serial(config)?;Ok(read_many(port.as_mut(),config.slave,address,1)?[0])
}
#[derive(Debug,Clone,Copy)]
pub struct N1200Sample{
    pub firmware:u16,pub pv:f64,pub sp_raw:i16,pub sp_display_candidate:f64,pub power:f64,pub celsius:bool,
    pub dppo:u16,pub input_type:u16,pub status1:u16,pub status2:u16,pub status3:u16,pub segment:u16,pub program:u16,
}
impl N1200Sample{
    pub fn pv_fault(&self)->bool{self.status3&0x003f!=0}
    pub fn control_enabled(&self)->bool{self.status2&2!=0}
}
fn interpret_n1200(values:&[u16],dppo:u16,input_type:u16,unit:u16,segment:u16,program:u16)->Result<N1200Sample>{
    if values.len()!=11{return Err("Bloque de telemetría incompleto".into());}
    if values[8]!=48{return Err(format!("ID {}: no es el N1200 estándar (48)",values[8]));}
    if dppo>3||unit>1||values[2]>1000||segment>9||program>20{return Err("Valores de estado fuera del mapa N1200".into());}
    let signed=|i:usize|f64::from(values[i] as i16);
    Ok(N1200Sample{firmware:values[7],pv:signed(1)/10.,sp_raw:values[0] as i16,
        sp_display_candidate:signed(0)/10_f64.powi(3-i32::from(dppo)),power:signed(2)/10.,celsius:unit==0,
        dppo,input_type,status1:values[6],status2:values[9],status3:values[10],segment,program})
}
/// Call only after operator confirms temperature sensor configuration. SP scale remains provisional.
/// Read-only session; each snapshot verifies device identity.
pub struct N1200Monitor{port:Box<dyn serialport::SerialPort>,slave:u8}
impl N1200Monitor{
    pub fn open(config:&SerialConfig)->Result<Self>{
        if config.stop_bits!=1{return Err("N1200 documentado con un bit de parada".into());}
        let mut port=open_serial(config)?;
        let id=read_many(port.as_mut(),config.slave,8,1)?[0];
        if id!=48{return Err(format!("ID {id}: no es el N1200 estándar (48)"));}
        Ok(Self{port,slave:config.slave})
    }
    pub fn sample(&mut self)->Result<N1200Sample>{
        let p=self.port.as_mut();let s=self.slave;
        let values=read_many(p,s,0,11)?;
        if values[8]!=48{return Err(format!("Cambio de identidad: {}",values[8]));}
        let dppo=read_many(p,s,30,1)?[0];let input_type=read_many(p,s,43,1)?[0];
        let unit=read_many(p,s,67,1)?[0];let program=read_many(p,s,70,3)?;
        interpret_n1200(&values,dppo,input_type,unit,program[0],program[2])
    }
}
#[cfg(test)]
mod n1200_tests{
    use super::*;
    #[test]fn multi(){
        let mut frame=vec![1,3,6,0,25,255,246,2,213];let sum=crc(&frame).to_le_bytes();frame.extend_from_slice(&sum);
        assert_eq!(decode_many(1,3,&frame).unwrap(),vec![25,65526,725]);assert!(decode_many(1,2,&frame).is_err());
    }
    #[test]fn scaling_and_identity(){
        let mut v=vec![0;11];v[0]=250;v[1]=(-125i16) as u16;v[2]=725;v[7]=200;v[8]=48;v[9]=2;
        let t=interpret_n1200(&v,2,1,0,1,2).unwrap();assert_eq!(t.pv,-12.5);assert_eq!(t.power,72.5);assert_eq!(t.sp_display_candidate,25.);assert!(t.control_enabled());
        v[10]=1;assert!(interpret_n1200(&v,2,1,0,1,2).unwrap().pv_fault());
        v[8]=18;assert!(interpret_n1200(&v,2,1,0,1,2).is_err());
    }
}
pub fn probe_novus(config:&SerialConfig,addresses:&[u16])->Result<String>{
    if addresses.is_empty()||addresses.len()>8{return Err("Seleccionar entre 1 y 8 registros".into());}
    let mut lines=vec![];let mut success=false;
    for &a in addresses{
        match read_register(config,a){
            Ok(v)=>{success=true;lines.push(format!("Registro PDU {a}: {v} (0x{v:04X}; i16 {})",v as i16));}
            Err(e)=>lines.push(format!("Registro PDU {a}: ERROR — {e}")),
        }
    }
    let text=lines.join("\n");
    if success{Ok(text)}else{Err(text)}
}
#[derive(Debug)]
pub struct HpReading{pub id:String,pub frequency_hz:f64,pub voltage_v:f64,pub capacitance_f:f64,pub tan_delta:f64,pub raw:String}
#[cfg(windows)]
mod visa{
    use super::{HpReading,Result};
    use libloading::os::windows::{Library,LOAD_LIBRARY_SEARCH_SYSTEM32};
    use std::ffi::{CString,c_char};
    type OpenRm=unsafe extern "system" fn(*mut u32)->i32;
    type Open=unsafe extern "system" fn(u32,*const c_char,u32,u32,*mut u32)->i32;
    type Close=unsafe extern "system" fn(u32)->i32;
    type Set=unsafe extern "system" fn(u32,u32,usize)->i32;
    type WriteFn=unsafe extern "system" fn(u32,*const u8,u32,*mut u32)->i32;
    type ReadFn=unsafe extern "system" fn(u32,*mut u8,u32,*mut u32)->i32;
    struct Session{_lib:Library,rm:u32,instr:u32,close:Close,write:WriteFn,read:ReadFn}
    fn check(code:i32,operation:&str)->Result<()>{
        if code<0{Err(format!("{operation}: VISA 0x{:08X}",code as u32))}else{Ok(())}
    }
    impl Drop for Session{fn drop(&mut self){unsafe{if self.instr!=0{(self.close)(self.instr);}if self.rm!=0{(self.close)(self.rm);}}}}
    impl Session{
        fn open(resource:&str)->Result<Self>{
            if !resource.starts_with("GPIB")||!resource.ends_with("::INSTR"){return Err("Se requiere recurso GPIB INSTR".into());}
            let resource=CString::new(resource).map_err(|_|"Recurso inválido")?;
            // Load from Windows system directory only, not the working directory.
            let names=if cfg!(target_pointer_width="64"){["visa64.dll","visa32.dll"]}else{["visa32.dll","visa32.dll"]};
            let lib=names.iter().find_map(|name|unsafe{Library::load_with_flags(*name,LOAD_LIBRARY_SEARCH_SYSTEM32).ok()}).ok_or("NI-VISA no encontrado. Instalar NI-VISA de la arquitectura correcta.")?;
            unsafe{
                let open_rm:OpenRm=*lib.get(b"viOpenDefaultRM\0").map_err(|e|e.to_string())?;
                let open:Open=*lib.get(b"viOpen\0").map_err(|e|e.to_string())?;
                let close:Close=*lib.get(b"viClose\0").map_err(|e|e.to_string())?;
                let set:Set=*lib.get(b"viSetAttribute\0").map_err(|e|e.to_string())?;
                let write:WriteFn=*lib.get(b"viWrite\0").map_err(|e|e.to_string())?;
                let read:ReadFn=*lib.get(b"viRead\0").map_err(|e|e.to_string())?;
                let mut s=Self{_lib:lib,rm:0,instr:0,close,write,read};
                check(open_rm(&mut s.rm),"viOpenDefaultRM")?;
                check(open(s.rm,resource.as_ptr(),0,3000,&mut s.instr),"viOpen")?;
                check(set(s.instr,0x3fff001a,5000),"Configurar timeout")?;
                Ok(s)
            }
        }
        fn write(&mut self,command:&str)->Result<()>{
            let data=format!("{command}\n");let mut written=0;
            check(unsafe{(self.write)(self.instr,data.as_ptr(),data.len() as u32,&mut written)},command)?;
            if written as usize!=data.len(){return Err("Escritura VISA incompleta".into());}Ok(())
        }
        fn query(&mut self,command:&str)->Result<String>{
            self.write(command)?;let mut bytes=[0u8;4096];let mut n=0;
            let code=unsafe{(self.read)(self.instr,bytes.as_mut_ptr(),bytes.len() as u32,&mut n)};
            check(code,command)?;if n==0||n as usize>=bytes.len(){return Err("Respuesta VISA vacía o demasiado larga".into());}
            String::from_utf8(bytes[..n as usize].to_vec()).map(|s|s.trim().to_owned()).map_err(|e|e.to_string())
        }
        fn identify(&mut self)->Result<String>{
            let id=self.query("*IDN?")?;
            if !id.split(',').any(|s|s.trim().eq_ignore_ascii_case("4284A")){return Err(format!("El instrumento no se identifica como HP 4284A: {id}"));}Ok(id)
        }
    }
    pub struct HpSession{session:Session,id:String}
    impl HpSession{
        pub fn open(resource:&str)->Result<Self>{
            let mut session=Session::open(resource)?;let id=session.identify()?;
            let mode=session.query("FUNC:IMP?")?;
            let trigger=session.query("TRIG:SOUR?")?;
            let form=session.query("FORM?")?;
            if !mode.eq_ignore_ascii_case("CPD")||!trigger.eq_ignore_ascii_case("BUS")||!form.to_ascii_uppercase().starts_with("ASC"){
                return Err(format!("Configurar HP en Cp-D, BUS y ASCII. Actual: {mode}/{trigger}/{form}"));
            }
            // The operator configures voltage, DC bias, correction and fixture locally.
            Ok(Self{session,id})
        }
        pub fn point(&mut self,target:f64,max_voltage:f64)->Result<HpReading>{
            if !(20.0..=1e6).contains(&target)||!(0.005..=2.0).contains(&max_voltage){return Err("Frecuencia o límite de tensión inválidos".into());}
            let s=&mut self.session;
            let voltage_v:f64=s.query("VOLT?")?.parse().map_err(|_|"Tensión HP inválida")?;
            if !(0.005..=max_voltage+1e-9).contains(&voltage_v){return Err(format!("Tensión actual {voltage_v} V supera el límite o no es válida."));}
            // Changing frequency is the only oscillator setting written by the sweep.
            s.write(&format!("FREQ {target:.9}"))?;
            let frequency_hz:f64=s.query("FREQ?")?.parse().map_err(|_|"Frecuencia HP inválida")?;
            if !(20.0..=1e6).contains(&frequency_hz){return Err("Frecuencia devuelta fuera de rango".into());}
            let error=s.query("SYST:ERR?")?;
            if error.split(',').next().and_then(|x|x.trim().parse::<i32>().ok())!=Some(0){return Err(format!("HP antes de disparar: {error}"));}
            s.write("TRIG:IMM")?;
            let raw=s.query("FETCH?")?;
            let error=s.query("SYST:ERR?")?;
            if error.split(',').next().and_then(|x|x.trim().parse::<i32>().ok())!=Some(0){return Err(format!("HP después de disparar: {error}"));}
            let value=crate::instrument::parse_hp_fetch(&raw)?;
            if value.capacitance_f<=0.{return Err(format!("Cp inválida: {raw}"));}
            Ok(HpReading{id:self.id.clone(),frequency_hz,voltage_v,capacitance_f:value.capacitance_f,tan_delta:value.tan_delta,raw})
        }
    }
    pub fn resources()->Result<Vec<String>>{
        type Find=unsafe extern "system" fn(u32,*const c_char,*mut u32,*mut u32,*mut c_char)->i32;
        type Next=unsafe extern "system" fn(u32,*mut c_char)->i32;
        let names=if cfg!(target_pointer_width="64"){["visa64.dll","visa32.dll"]}else{["visa32.dll","visa32.dll"]};
        let lib=names.iter().find_map(|name|unsafe{Library::load_with_flags(*name,LOAD_LIBRARY_SEARCH_SYSTEM32).ok()}).ok_or("NI-VISA no encontrado")?;
        unsafe{
            let open:OpenRm=*lib.get(b"viOpenDefaultRM\0").map_err(|e|e.to_string())?;
            let close:Close=*lib.get(b"viClose\0").map_err(|e|e.to_string())?;
            let find:Find=*lib.get(b"viFindRsrc\0").map_err(|e|e.to_string())?;
            let next:Next=*lib.get(b"viFindNext\0").map_err(|e|e.to_string())?;
            struct Guard(u32,Close);
            impl Drop for Guard{fn drop(&mut self){if self.0!=0{unsafe{(self.1)(self.0);}}}}
            let mut rm=Guard(0,close);check(open(&mut rm.0),"viOpenDefaultRM")?;
            let mut list=Guard(0,close);let mut count=0;let mut desc=[0 as c_char;256];
            let query=CString::new("GPIB?*INSTR").unwrap();
            let code=find(rm.0,query.as_ptr(),&mut list.0,&mut count,desc.as_mut_ptr());
            if code as u32==0xbfff0011{return Ok(vec![]);}
            check(code,"viFindRsrc")?;
            let mut found=Vec::new();
            for i in 0..count.min(256){
                if i>0{desc.fill(0);check(next(list.0,desc.as_mut_ptr()),"viFindNext")?;}
                let bytes:Vec<u8>=desc.iter().take_while(|&&v|v!=0).map(|&v|v as u8).collect();
                if let Ok(s)=String::from_utf8(bytes){found.push(s);}
            }
            Ok(found)
        }
    }
    pub fn identify(resource:&str)->Result<String>{Session::open(resource)?.identify()}
    pub fn measure(resource:&str)->Result<HpReading>{
        let mut s=Session::open(resource)?;let id=s.identify()?;
        // Require operator-configured Cp-D / BUS / ASCII mode. Do not change oscillator or bias.
        let mode=s.query("FUNC:IMP?")?;if !mode.eq_ignore_ascii_case("CPD"){return Err(format!("Configure Cp-D en el HP primero: {mode}"));}
        let trigger=s.query("TRIG:SOUR?")?;if !trigger.eq_ignore_ascii_case("BUS"){return Err(format!("Configure disparo BUS primero: {trigger}"));}
        let form=s.query("FORM?")?;if !form.to_ascii_uppercase().starts_with("ASC"){return Err(format!("Configure formato ASCII primero: {form}"));}
        let frequency_hz:f64=s.query("FREQ?")?.parse().map_err(|_|"Frecuencia HP inválida")?;
        let voltage_v:f64=s.query("VOLT?")?.parse().map_err(|_|"Tensión HP inválida")?;
        if !(20.0..=1e6).contains(&frequency_hz)||!(0.005..=2.0).contains(&voltage_v){return Err("Frecuencia o tensión fuera de rango del diagnóstico estándar (20 Hz–1 MHz, 5 mV–2 V)".into());}
        s.write("ABOR;:INIT")?;
        s.write("TRIG:IMM")?;
        let raw=s.query("FETCH?")?;
        let error=s.query("SYST:ERR?")?;
        if error.split(',').next().and_then(|x|x.trim().parse::<i32>().ok())!=Some(0){return Err(format!("Error del HP: {error}"));}
        let value=crate::instrument::parse_hp_fetch(&raw)?;
        if value.capacitance_f<=0.{return Err(format!("Capacitancia inválida: {raw}"));}
        Ok(HpReading{id,frequency_hz,voltage_v,capacitance_f:value.capacitance_f,tan_delta:value.tan_delta,raw})
    }
}
pub fn hp_identify(resource:&str)->Result<String>{
    #[cfg(windows)]{visa::identify(resource)}
    #[cfg(not(windows))]{let _=resource;Err("Backend VISA de esta versión disponible solo en Windows".into())}
}
pub fn hp_measure(resource:&str)->Result<HpReading>{
    #[cfg(windows)]{visa::measure(resource)}
    #[cfg(not(windows))]{let _=resource;Err("Backend VISA de esta versión disponible solo en Windows".into())}
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn crc_known(){assert_eq!(request(1,0),[1,3,0,0,0,1,0x84,0x0a]);}
    #[test]fn response(){
        let mut f=vec![1,3,2,0x12,0x34];f.extend_from_slice(&crc(&f).to_le_bytes());
        assert_eq!(decode(1,&f).unwrap(),0x1234);assert!(decode(2,&f).is_err());f[3]^=1;assert!(decode(1,&f).is_err());
    }
    #[test]fn exception(){let mut f=vec![1,0x83,2];f.extend_from_slice(&crc(&f).to_le_bytes());assert!(decode(1,&f).unwrap_err().contains("0x02"));}
}

#[cfg(windows)]
pub use visa::HpSession;
#[cfg(not(windows))]
pub struct HpSession;
#[cfg(not(windows))]
impl HpSession{
    pub fn open(_: &str)->Result<Self>{Err("VISA real disponible solo en Windows".into())}
    pub fn point(&mut self,_:f64,_:f64)->Result<HpReading>{Err("VISA no disponible".into())}
}
#[derive(Clone,Debug)]
pub struct ProgramRaw{
    pub slot:u16,pub time_base:u16,pub dppo:u16,pub unit:u16,pub tolerance:u16,pub link:u16,
    pub times:Vec<u16>,pub setpoints:Vec<i16>,pub events:Vec<u16>,
}
/// Direct addressing: does not change the editor selection, SP, enable or running program.
pub fn read_program(c:&SerialConfig,slot:u16)->Result<ProgramRaw>{
    if !(1..=20).contains(&slot){return Err("Programa fuera de 1–20".into());}
    let mut monitor=N1200Monitor::open(c)?;
    let p=monitor.port.as_mut();let s=monitor.slave;let i=slot-1;
    let time_base=read_many(p,s,14,1)?[0];let dppo=read_many(p,s,30,1)?[0];let unit=read_many(p,s,67,1)?[0];
    let tolerance=read_many(p,s,280+i,1)?[0];let link=read_many(p,s,300+i,1)?[0];
    let times=read_many(p,s,320+9*i,9)?;
    let setpoints=read_many(p,s,500+10*i,10)?.into_iter().map(|v|v as i16).collect();
    let events=read_many(p,s,100+9*i,9)?;
    Ok(ProgramRaw{slot,time_base,dppo,unit,tolerance,link,times,setpoints,events})
}

pub fn hp_resources()->Result<Vec<String>>{
    #[cfg(windows)]{visa::resources()}
    #[cfg(not(windows))]{Err("Enumeración VISA disponible solo en Windows".into())}
}
