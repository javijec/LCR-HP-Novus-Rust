//! Strict connection configuration, atomically replaced after complete validation.
use std::{collections::HashMap,fs,io::Write,path::Path};
const KEYS:[&str;5]=["hp","port","baud","parity","slave"];
fn parse(text:&str)->Result<HashMap<String,String>,String>{
    let mut values=HashMap::new();
    for line in text.lines(){
        let (k,v)=line.split_once('=').ok_or("Línea de configuración inválida")?;
        if !KEYS.contains(&k)||v.trim().is_empty()||v.contains('\r')||values.insert(k.to_owned(),v.to_owned()).is_some(){return Err("Clave duplicada, desconocida o vacía".into());}
    }
    if !KEYS.iter().all(|k|values.contains_key(*k)){return Err("Configuración incompleta".into());}
    if !values["hp"].starts_with("GPIB")||!values["hp"].ends_with("::INSTR"){return Err("Recurso VISA inválido".into());}
    if !matches!(values["baud"].parse::<u32>(),Ok(1200|2400|4800|9600|19200|38400|57600|115200)){return Err("Baudios inválidos".into());}
    if !matches!(values["parity"].trim().to_lowercase().as_str(),"even"|"none"|"odd"|"par"|"ninguna"|"impar"){return Err("Paridad inválida".into());}
    if !matches!(values["slave"].parse::<u8>(),Ok(1..=247)){return Err("Dirección inválida".into());}
    Ok(values)
}
pub fn load(path:&Path)->Result<Option<HashMap<String,String>>,String>{
    match fs::read_to_string(path){Ok(text)=>parse(&text).map(Some),Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Ok(None),Err(e)=>Err(e.to_string())}
}
pub fn save(path:&Path,text:&str)->Result<(),String>{
    parse(text)?;
    let dir=path.parent().filter(|p|!p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut file=tempfile::NamedTempFile::new_in(dir).map_err(|e|e.to_string())?;
    file.write_all(text.as_bytes()).and_then(|_|file.as_file().sync_all()).map_err(|e|e.to_string())?;
    file.persist(path).map_err(|e|e.error.to_string())?;
    Ok(())
}
#[cfg(test)]
mod tests{
    use super::*;
    const GOOD:&str="hp=GPIB0::17::INSTR\nport=COM3\nbaud=19200\nparity=even\nslave=1\n";
    #[test]fn invalid_does_not_replace(){
        let dir=tempfile::tempdir().unwrap();let path=dir.path().join("settings.conf");
        assert!(load(&path).unwrap().is_none());save(&path,GOOD).unwrap();
        assert!(save(&path,"hp=GPIB0::9::INSTR\n").is_err());
        assert_eq!(load(&path).unwrap().unwrap()["hp"],"GPIB0::17::INSTR");
        save(&path,&GOOD.replace("COM3","COM4")).unwrap();
        assert_eq!(load(&path).unwrap().unwrap()["port"],"COM4");
        fs::write(&path,"hp=GPIB0::9::INSTR\n").unwrap();assert!(load(&path).is_err());
    }
}
