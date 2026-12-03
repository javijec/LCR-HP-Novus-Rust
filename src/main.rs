#[cfg(feature = "gui")]
mod gui;

use lcr_rust::{dielectric::{calculate, Geometry}, instrument::{LcrMeter, SimulatedLcr}, sweep::frequencies};
use std::{env, fs::OpenOptions, io::{BufWriter, Write}};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = env::args().collect();
    #[cfg(feature = "gui")]
    if args.len() == 1 || args.get(1).map(String::as_str) == Some("gui") {
        return gui::launch().map_err(|e| e.to_string().into());
    }
    if args.get(1).map(String::as_str) == Some("simulate-thermal") { return simulate_thermal(&args); }
    if args.len() != 8 || args[1] != "simulate" {
        eprintln!("Uso: lcr-rust simulate <f_min_Hz> <f_max_Hz> <puntos_decada> <diametro_mm> <espesor_mm> <salida.csv>");
        eprintln!("       lcr-rust simulate-thermal <t_min> <t_max> <paso_C> <subida_C_min> <bajada_C_min> <meseta_min> <diametro_mm> <espesor_mm> <carpeta_nueva>");
        return Ok(());
    }
    let grid = frequencies(args[2].parse()?, args[3].parse()?, args[4].parse()?)?;
    let geometry = Geometry::Circular { diameter_mm: args[5].parse()? };
    let thickness: f64 = args[6].parse()?;
    geometry.area_m2()?;
    if !thickness.is_finite() || thickness <= 0.0 { return Err("espesor invalido".into()); }
    let file = OpenOptions::new().write(true).create_new(true).open(&args[7])?;
    let mut output = BufWriter::new(file);
    writeln!(output, "source,frequency_hz,capacitance_f,tan_delta,epsilon_real,epsilon_loss")?;
    let mut instrument = SimulatedLcr;
    for frequency in grid {
        let m = instrument.measure(frequency)?;
        let d = calculate(geometry, thickness, m.capacitance_f, m.tan_delta)?;
        writeln!(output, "SIMULATION,{:.12e},{:.12e},{:.12e},{:.12e},{:.12e}", frequency,m.capacitance_f,m.tan_delta,d.epsilon_real,d.epsilon_loss)?;
    }
    output.flush()?;
    eprintln!("Datos SIMULADOS guardados en {}. No se ha conectado ningun instrumento.", args[7]);
    Ok(())
}

fn simulate_thermal(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    use lcr_rust::thermal::Profile;
    if args.len() != 11 { return Err("simulate-thermal requiere nueve argumentos; ejecutar sin argumentos para ayuda".into()); }
    let profile = Profile { minimum_c:args[2].parse()?, maximum_c:args[3].parse()?,
        step_c:args[4].parse()?, heating_c_min:args[5].parse()?, cooling_c_min:args[6].parse()?, hold_min:args[7].parse()? };
    let geometry = Geometry::Circular { diameter_mm:args[8].parse()? };
    let thickness: f64 = args[9].parse()?;
    geometry.area_m2()?;
    if !thickness.is_finite() || thickness <= 0.0 { return Err("espesor invalido".into()); }
    let points = profile.points()?;
    let grid = frequencies(100.0,1_000_000.0,4)?;
    let dir = std::path::Path::new(&args[10]);
    std::fs::create_dir(dir)?;
    let mut raw = BufWriter::new(OpenOptions::new().write(true).create_new(true).open(dir.join("original.csv"))?);
    let mut converted = BufWriter::new(OpenOptions::new().write(true).create_new(true).open(dir.join("convertido.csv"))?);
    writeln!(raw,"source,phase,elapsed_min,temperature_c,frequency_hz,capacitance_f,tan_delta")?;
    writeln!(converted,"source,phase,elapsed_min,temperature_c,frequency_hz,epsilon_real,tan_delta,epsilon_loss")?;
    let mut meter = SimulatedLcr;
    for point in points {
        for &frequency in &grid {
            let m = meter.measure(frequency)?;
            let d = calculate(geometry,thickness,m.capacitance_f,m.tan_delta)?;
            writeln!(raw,"SIMULATION,{},{:.6},{:.6},{:.12e},{:.12e},{:.12e}",point.phase.label(),point.elapsed_min,point.temperature_c,frequency,m.capacitance_f,m.tan_delta)?;
            writeln!(converted,"SIMULATION,{},{:.6},{:.6},{:.12e},{:.12e},{:.12e},{:.12e}",point.phase.label(),point.elapsed_min,point.temperature_c,frequency,d.epsilon_real,d.tan_delta,d.epsilon_loss)?;
        }
    }
    raw.flush()?; converted.flush()?;
    eprintln!("Simulacion offline. El tiempo es virtual y no hay conexion a instrumentos.");
    Ok(())
}
