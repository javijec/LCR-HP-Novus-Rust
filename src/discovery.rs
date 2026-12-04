//! Explicit, cancellable discovery. Never run during acquisition or on an occupied bus.
use crate::hardware::{self,SerialConfig,Parity,N1200Monitor};
use std::sync::atomic::{AtomicBool,Ordering};
pub fn hp(stop:&AtomicBool)->Result<String,String>{
    for resource in hardware::hp_resources()? {
        if stop.load(Ordering::Relaxed){return Err("Búsqueda cancelada".into());}
        if hardware::hp_identify(&resource).is_ok(){if stop.load(Ordering::Relaxed){return Err("Búsqueda cancelada".into());}return Ok(resource);}
    }
    Err("No se encontró HP 4284A entre los recursos VISA GPIB".into())
}
pub fn novus(stop:&AtomicBool,preferred:SerialConfig)->Result<SerialConfig,String>{
    let ports=hardware::ports()?;
    let mut candidates=vec![preferred.clone()];
    // Prioritize likely lab settings; advanced addresses are entered manually.
    for port in ports{
        for (baud,parity) in [(19200,Parity::Even),(9600,Parity::None),(19200,Parity::None),(9600,Parity::Even),(38400,Parity::Even),(38400,Parity::None)]{
            for slave in [preferred.slave,1,2]{
                candidates.push(SerialConfig{port:port.clone(),baud,parity,stop_bits:1,slave});
            }
        }
    }
    for c in candidates{
        if stop.load(Ordering::Relaxed){return Err("Búsqueda cancelada".into());}
        if let Ok(mut monitor)=N1200Monitor::open(&c){
            if monitor.sample().is_ok(){if stop.load(Ordering::Relaxed){return Err("Búsqueda cancelada".into());}return Ok(c);}
        }
    }
    Err("N1200 no encontrado con las combinaciones probadas. Revisar puerto, dirección y velocidad manualmente.".into())
}
