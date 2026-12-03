//! Hardware diagnostics: HP VISA (Windows), Modbus RTU (read holding register only).
use std::{io::{Read,Write},time::Duration};
type Result<T>=std::result::Result<T,String>;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Parity{None,Even,Odd}
#[derive(Clone,Debug)]
pub struct SerialConfig{pub port:String,pub baud:u32,pub parity:Parity,pub stop_bits:u8,pub slave:u8}
pub fn ports()->Result<Vec<String>>{
    serialport::available_ports().map(|p|p.into_iter().map(|x|x.port_name).collect()).map_err(|e|e.to_string())
}
fn crc(bytes:&[u8])->u16{
    let mut crc=0xffffu16;
    for b in bytes{crc^=u16::from(*b);for _ in 0..8{crc=if crc&1!=0{(crc>>1)^0xa001}else{crc>>1};}}
    crc
}
fn request(slave:u8,address:u16)->[u8;8]{
    let [hi,lo]=address.to_be_bytes();let mut data=[slave,3,hi,lo,0,1,0,0];
    let sum=crc(&data[..6]).to_le_bytes();data[6..].copy_from_slice(&sum);data
}
fn decode(slave:u8,frame:&[u8])->Result<u16>{
    if frame.len()<5{return Err("Trama Modbus corta".into());}
    let n=frame.len();if crc(&frame[..n-2])!=u16::from_le_bytes([frame[n-2],frame[n-1]]){return Err("CRC Modbus incorrecto".into());}
    if frame[0]!=slave{return Err("Dirección de esclavo inesperada".into());}
    if frame[1]==0x83&&n==5{return Err(format!("Excepción Modbus 0x{:02X}",frame[2]));}
    if frame[1]!=3||frame[2]!=2||n!=7{return Err("Respuesta FC03 inesperada".into());}
    Ok(u16::from_be_bytes([frame[3],frame[4]]))
}
fn receive(port:&mut dyn serialport::SerialPort,slave:u8)->Result<u16>{
    let mut head=[0u8;3];port.read_exact(&mut head).map_err(|e|format!("Sin respuesta Modbus válida: {e}"))?;
    let len=match(head[1],head[2]){(3,2)=>7, (0x83,_)=>5,_=>return Err(format!("Cabecera Modbus inesperada: {head:02X?}"))};
    let mut frame=vec![0u8;len];frame[..3].copy_from_slice(&head);
    port.read_exact(&mut frame[3..]).map_err(|e|format!("Respuesta incompleta: {e}"))?;
    decode(slave,&frame)
}
pub fn read_register(config:&SerialConfig,address:u16)->Result<u16>{
    if !(1..=247).contains(&config.slave)||config.port.trim().is_empty()||!matches!(config.baud,9600|19200|38400)||!matches!(config.stop_bits,1|2){return Err("Parámetros serie inválidos".into());}
    let parity=match config.parity{Parity::None=>serialport::Parity::None,Parity::Even=>serialport::Parity::Even,Parity::Odd=>serialport::Parity::Odd};
    let stop=if config.stop_bits==1{serialport::StopBits::One}else{serialport::StopBits::Two};
    let mut port=serialport::new(config.port.trim(),config.baud).data_bits(serialport::DataBits::Eight).parity(parity).stop_bits(stop).flow_control(serialport::FlowControl::None).timeout(Duration::from_millis(1500)).open().map_err(|e|format!("No se pudo abrir {}: {e}",config.port))?;
    // Establish a silent interval, then discard stale input. No broadcast and no write functions.
    std::thread::sleep(Duration::from_millis(10));
    port.clear(serialport::ClearBuffer::Input).map_err(|e|e.to_string())?;
    port.write_all(&request(config.slave,address)).map_err(|e|format!("Error de transmisión FC03: {e}"))?;
    receive(port.as_mut(),config.slave)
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
