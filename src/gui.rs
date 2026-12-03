//! Native front panel. Simulation is the only enabled backend.
use eframe::egui::{self,Color32,RichText};
use lcr_rust::storage::{self,Series};
#[path="workspace.rs"]
mod workspace;
use lcr_rust::hardware::{self,Parity,SerialConfig};
use egui_plot::{Legend,Line,Plot,PlotPoints,Points};
use lcr_rust::{acquisition::{self,Mode,Settings,Summary,Sweep,Reading},dielectric::Geometry,thermal::Phase};
use std::{path::PathBuf,sync::{Arc,atomic::{AtomicBool,Ordering},mpsc::{self,Receiver,TryRecvError}},thread,time::Duration};

pub fn launch()->eframe::Result<()> {
    let options=eframe::NativeOptions{viewport:egui::ViewportBuilder::default().with_inner_size([1440.,900.]).with_min_inner_size([900.,600.]),..Default::default()};
    eframe::run_native("LCR Studio | HP 4284A + Novus",options,Box::new(|cc|{
        theme(&cc.egui_ctx,true);Ok(Box::new(Panel::default()))
    }))
}
enum Event { Sweep(Sweep),Done(Result<Summary,String>) }
#[derive(PartialEq,Eq,Clone,Copy)]
enum Shape { Circle,Rectangle,Custom }
#[derive(PartialEq,Eq,Clone,Copy)]
enum Axis { Temperature,Frequency }
#[derive(PartialEq,Eq,Clone,Copy)]
enum Tab { Acquisition, Configuration, Instruments, Results, Programs, Real }
struct Panel {
    workspace:workspace::Workspace,
    s:Settings,output:String,shape:Shape,diameter:f64,side_a:f64,side_b:f64,area:f64,
    real:bool,rx:Option<Receiver<Event>>,cancel:Option<Arc<AtomicBool>>,
    data:Vec<Sweep>,freqs:Vec<f64>,total:usize,status:String,error:bool,
    freq_index:usize,sweep_index:usize,follow:bool,axis:Axis,dir:Option<PathBuf>,
    tab:Tab,dark:bool,selected:Vec<bool>,heating:bool,hold:bool,cooling:bool,log_x:bool,log_y:bool,
    profile_path:String,archive_root:String,archive_path:String,archives:Vec<PathBuf>,export_path:String,export_property:usize,
    visa:String,serial:String,baud:u32,parity:String,slave:u8,notice:String,notice_error:bool,archived:bool,
    monitor:Option<Receiver<Result<(f64,hardware::N1200Sample),String>>>,monitor_stop:Option<Arc<AtomicBool>>,monitor_data:Vec<(f64,hardware::N1200Sample)>,temperature_confirm:bool,stop_bits:u8,register:u16,diagnostic:Option<Receiver<(bool,String)>>,hp_report:String,novus_report:String,diagnostic_kind:u8,ports:Vec<String>,hp_confirm:bool,
}
impl Default for Panel {
    fn default()->Self {
        Self{workspace:workspace::Workspace::default(),s:Settings::default(),output:"mediciones".into(),shape:Shape::Circle,diameter:10.,side_a:10.,side_b:10.,area:100.,
        real:false,rx:None,cancel:None,data:vec![],freqs:vec![],total:0,status:"Listo para simular".into(),error:false,
        freq_index:0,sweep_index:0,follow:true,axis:Axis::Temperature,dir:None,
        tab:Tab::Acquisition,dark:true,selected:vec![],heating:true,hold:true,cooling:true,log_x:true,log_y:false,
        profile_path:"ensayo.profile".into(),archive_root:"mediciones".into(),archive_path:String::new(),archives:vec![],export_path:"resultado.svg".into(),export_property:0,
        visa:"GPIB0::17::INSTR".into(),serial:"COM3".into(),baud:19200,parity:"Sin paridad".into(),slave:1,notice:String::new(),notice_error:false,archived:false,
        monitor:None,monitor_stop:None,monitor_data:vec![],temperature_confirm:false,stop_bits:1,register:1,diagnostic:None,hp_report:"Sin probar".into(),novus_report:"Sin probar".into(),diagnostic_kind:0,ports:vec![],hp_confirm:false}
    }
}
impl Drop for Panel {
    fn drop(&mut self){if let Some(flag)=&self.cancel{flag.store(true,Ordering::Relaxed);}if let Some(flag)=&self.monitor_stop{flag.store(true,Ordering::Relaxed);}}
}
impl Panel {
    fn running(&self)->bool {self.rx.is_some()}
    fn settings(&self)->Settings {
        let mut s=self.s.clone();
        s.output=PathBuf::from(self.output.trim());
        s.geometry=match self.shape{Shape::Circle=>Geometry::Circular{diameter_mm:self.diameter},
            Shape::Rectangle=>Geometry::Rectangular{side1_mm:self.side_a,side2_mm:self.side_b},Shape::Custom=>Geometry::Other{area_mm2:self.area}};
        s
    }
    fn start(&mut self,ctx:&egui::Context) {
        if self.running()||self.real||self.diagnostic.is_some()||self.monitor.is_some()||self.workspace.busy(){return;}
        let s=self.settings();
        let plan=match s.plan(){Ok(p)=>p,Err(e)=>{self.error=true;self.status=e;return;}};
        let(tx,rx)=mpsc::channel();
        let cancel=Arc::new(AtomicBool::new(false));
        let flag=cancel.clone();let repaint=ctx.clone();
        let worker=thread::Builder::new().name("lcr-acquisition".into()).spawn(move||{
            let result=acquisition::run(s,&flag,|sweep|{
                if tx.send(Event::Sweep(sweep)).is_err(){flag.store(true,Ordering::Relaxed);}
                repaint.request_repaint();
            });
            let _=tx.send(Event::Done(result));repaint.request_repaint();
        });
        if let Err(e)=worker{self.error=true;self.status=e.to_string();return;}
        self.total=plan.points.len();self.freqs=plan.frequencies;
        self.select_defaults();self.archived=false;self.tab=Tab::Acquisition;
        self.data.clear();self.sweep_index=0;self.follow=true;self.dir=None;
        self.axis=if self.s.mode==Mode::Thermal{Axis::Temperature}else{Axis::Frequency};
        self.rx=Some(rx);self.cancel=Some(cancel);self.status="Simulando…".into();self.error=false;
    }
    fn stop(&mut self){if let Some(flag)=&self.cancel{flag.store(true,Ordering::Relaxed);self.status="Deteniendo y guardando…".into();}}
    fn poll(&mut self){
        for _ in 0..64 {
            let event=match &self.rx{Some(rx)=>rx.try_recv(),None=>break};
            match event{
                Ok(Event::Sweep(s))=>{self.data.push(s);if self.follow{self.sweep_index=self.data.len()-1;}}
                Ok(Event::Done(result))=>{
                    self.rx=None;self.cancel=None;
                    match result{
                        Ok(s)=>{self.dir=Some(s.directory);self.status=format!("{} · {} barridos · {} registros",if s.cancelled{"Detenido"}else{"Finalizado"},s.sweeps,s.rows);}
                        Err(e)=>{self.error=true;self.status=e;}
                    }break;
                }
                Err(TryRecvError::Empty)=>break,
                Err(TryRecvError::Disconnected)=>{self.rx=None;self.cancel=None;self.error=true;self.status="Trabajador interrumpido; revisar archivos parciales".into();break;}
            }
        }
    }
    fn controls(&mut self,ui:&mut egui::Ui,ctx:&egui::Context) {
        let running=self.running();
        ui.heading("Parámetros del ensayo");
        ui.label("Los cambios se aplican al próximo ensayo.");
        ui.add_space(8.);
        ui.add_enabled_ui(!running,|ui|{
            ui.horizontal(|ui|{ui.selectable_value(&mut self.real,false,"Simulación");ui.selectable_value(&mut self.real,true,"Real");});
            if self.real{ui.colored_label(Color32::LIGHT_YELLOW,"Modo real bloqueado: faltan drivers validados.");}
            section(ui,"01  /  ENSAYO");
            ui.horizontal(|ui|{ui.selectable_value(&mut self.s.mode,Mode::Thermal,"Ciclo térmico");ui.selectable_value(&mut self.s.mode,Mode::Frequency,"Frecuencia");});
            section(ui,"02  /  TEMPERATURA");
            number(ui,if self.s.mode==Mode::Thermal{"Inicial (°C)"}else{"Fija (°C)"},&mut self.s.profile.minimum_c,1.);
            if self.s.mode==Mode::Thermal {
                number(ui,"Máxima (°C)",&mut self.s.profile.maximum_c,1.);
                number(ui,"Paso (°C)",&mut self.s.profile.step_c,0.5);
                number(ui,"Subida (°C/min)",&mut self.s.profile.heating_c_min,0.1);
                number(ui,"Bajada (°C/min)",&mut self.s.profile.cooling_c_min,0.1);
                number(ui,"Meseta (min)",&mut self.s.profile.hold_min,1.);
            }
            section(ui,"03  /  LCR · Cp-D");
            number(ui,"Desde (Hz)",&mut self.s.f_min,10.);
            number(ui,"Hasta (Hz)",&mut self.s.f_max,1000.);
            ui.horizontal(|ui|{ui.label("Intervalos/década");ui.add(egui::DragValue::new(&mut self.s.per_decade).range(1..=100));});
            number(ui,"Tensión (V)",&mut self.s.voltage,0.05);
            ui.small("Tensión: metadato del ensayo simulado.");
            section(ui,"04  /  MUESTRA");
            egui::ComboBox::from_id_salt("geometry").selected_text(match self.shape{Shape::Circle=>"Circular",Shape::Rectangle=>"Rectangular",Shape::Custom=>"Área personalizada"}).show_ui(ui,|ui|{
                ui.selectable_value(&mut self.shape,Shape::Circle,"Circular");
                ui.selectable_value(&mut self.shape,Shape::Rectangle,"Rectangular");
                ui.selectable_value(&mut self.shape,Shape::Custom,"Área personalizada");
            });
            match self.shape{
                Shape::Circle=>number(ui,"Diámetro (mm)",&mut self.diameter,0.1),
                Shape::Rectangle=>{number(ui,"Lado A (mm)",&mut self.side_a,0.1);number(ui,"Lado B (mm)",&mut self.side_b,0.1);}
                Shape::Custom=>number(ui,"Área (mm²)",&mut self.area,0.1),
            }
            number(ui,"Espesor (mm)",&mut self.s.thickness,0.01);
            section(ui,"05  /  ARCHIVOS Y SIMULACIÓN");
            ui.label("Carpeta base");ui.text_edit_singleline(&mut self.output);
            ui.horizontal(|ui|{ui.label("Demora por barrido (ms)");ui.add(egui::DragValue::new(&mut self.s.delay_ms).range(0..=5000));});
            ui.small("Carpeta nueva por ensayo; tiempo virtual.");
        });
        ui.separator();
        ui.horizontal(|ui|{
            if ui.add_enabled(!running&&!self.real&&self.diagnostic.is_none()&&self.monitor.is_none()&&!self.workspace.busy(),egui::Button::new(RichText::new("▶ Iniciar").strong())).clicked(){self.start(ctx);}
            if ui.add_enabled(running,egui::Button::new("■ Detener")).clicked(){self.stop();}
        });
        if !running&&!self.real{
            match self.settings().plan(){Ok(p)=>{ui.small(format!("{} barridos × {} frecuencias = {} registros",p.points.len(),p.frequencies.len(),p.points.len()*p.frequencies.len()));}
            Err(e)=>{ui.colored_label(Color32::LIGHT_RED,e);}}
        }
    }
    fn select_defaults(&mut self){
        self.selected=vec![false;self.freqs.len()];
        for target in [1000.,10000.,100000.]{
            if let Some((i,_))=self.freqs.iter().enumerate().min_by(|(_,a),(_,b)|((**a/target).log10().abs()).total_cmp(&((**b/target).log10().abs()))){self.selected[i]=true;}
        }
        self.freq_index=self.selected.iter().position(|x|*x).unwrap_or(0);
    }
    fn tell(&mut self,result:Result<(),String>,ok:&str){match result{Ok(())=>{self.notice=ok.into();self.notice_error=false;},Err(e)=>{self.notice=e;self.notice_error=true;}}}
    fn notice(&self,ui:&mut egui::Ui){if !self.notice.is_empty(){if self.notice_error{ui.colored_label(ui.visuals().error_fg_color,&self.notice);}else{ui.label(&self.notice);}}}
    fn apply_profile(&mut self,s:Settings){
        match s.geometry{Geometry::Circular{diameter_mm}=>{self.shape=Shape::Circle;self.diameter=diameter_mm;},
        Geometry::Rectangular{side1_mm,side2_mm}=>{self.shape=Shape::Rectangle;self.side_a=side1_mm;self.side_b=side2_mm;},
        Geometry::Other{area_mm2}=>{self.shape=Shape::Custom;self.area=area_mm2;}}
        self.output=s.output.to_string_lossy().into_owned();self.s=s;
    }
    fn profiles(&mut self,ui:&mut egui::Ui){
        card(ui,|ui|{
            ui.heading("Perfiles de ensayo");
            ui.label("Guarda y recupera todos los parámetros de adquisición.");
            ui.add_space(8.);
            ui.label("Archivo de perfil");
            ui.text_edit_singleline(&mut self.profile_path);
            ui.horizontal_wrapped(|ui|{
                if ui.button("Guardar nuevo").clicked(){let r=storage::save_profile(std::path::Path::new(self.profile_path.trim()),&self.settings());self.tell(r,"Perfil guardado.");}
                if ui.add_enabled(!self.running(),egui::Button::new("Cargar perfil")).clicked(){
                    match storage::load_profile(std::path::Path::new(self.profile_path.trim())){Ok(s)=>{self.apply_profile(s);self.tell(Ok(()),"Perfil cargado.");},Err(e)=>self.tell(Err(e),"")}
                }
                if ui.add_enabled(!self.running(),egui::Button::new("Restaurar valores")).clicked(){self.apply_profile(Settings::default());self.tell(Ok(()),"Valores restaurados.");}
            });
            ui.small("No se sobrescriben perfiles existentes. Elegí un nombre distinto para una revisión.");
            self.notice(ui);
        });
        ui.add_space(10.);
        card(ui,|ui|{
            ui.heading("Plan de adquisición");
            match self.settings().plan(){
                Ok(p)=>{
                    let duration=p.points.last().map(|p|p.elapsed_min).unwrap_or(0.);
                    ui.label(format!("{} barridos · {} frecuencias · {} registros",p.points.len(),p.frequencies.len(),p.points.len()*p.frequencies.len()));
                    ui.label(format!("Duración virtual: {duration:.1} min"));
                    let points:PlotPoints=p.points.iter().map(|p|[p.elapsed_min,p.temperature_c]).collect();
                    Plot::new("preview-profile").height(210.).x_axis_label("Tiempo (min)").y_axis_label("Temperatura (°C)").show(ui,|p|{p.line(Line::new(points).name("Consigna"));});
                }
                Err(e)=>{ui.colored_label(ui.visuals().error_fg_color,e);}
            }
        });
    }
    fn serial_config(&self)->SerialConfig{
        SerialConfig{port:self.serial.clone(),baud:self.baud,parity:match self.parity.as_str(){"Par"=>Parity::Even,"Impar"=>Parity::Odd,_=>Parity::None},stop_bits:self.stop_bits,slave:self.slave}
    }
    fn launch_diagnostic(&mut self,ctx:&egui::Context,kind:u8,work:impl FnOnce()->Result<String,String>+Send+'static){
        if self.diagnostic.is_some()||self.running()||self.monitor.is_some()||self.workspace.busy(){return;}
        let(tx,rx)=mpsc::channel();let ctx=ctx.clone();
        match thread::Builder::new().name("hardware-diagnostic".into()).spawn(move||{
            let result=match work(){Ok(s)=>(true,s),Err(e)=>(false,e)};
            let _=tx.send(result);ctx.request_repaint();
        }){
            Ok(_)=>{self.diagnostic_kind=kind;self.diagnostic=Some(rx);self.notice="Consultando instrumento…".into();self.notice_error=false;}
            Err(e)=>self.tell(Err(e.to_string()),""),
        }
    }
    fn poll_diagnostic(&mut self){
        let event=match &self.diagnostic{Some(rx)=>rx.try_recv(),None=>return};
        let(ok,message)=match event{Ok(v)=>v,Err(TryRecvError::Empty)=>return,Err(TryRecvError::Disconnected)=>(false,"Diagnóstico interrumpido".into())};
        self.diagnostic=None;
        let report=format!("{}\n{}",if ok{"Respuesta recibida"}else{"ERROR"},message);
        match self.diagnostic_kind{0=>self.hp_report=report,1=>self.novus_report=report,_=>{}}
        self.notice=if ok{"Diagnóstico finalizado. Sesión cerrada.".into()}else{"Diagnóstico fallido. Sesión cerrada.".into()};self.notice_error=!ok;
    }
    fn start_monitor(&mut self,ctx:&egui::Context){
        if self.running()||self.diagnostic.is_some()||self.monitor.is_some()||self.workspace.busy()||!self.temperature_confirm{return;}
        let config=self.serial_config();let(tx,rx)=mpsc::channel();let flag=Arc::new(AtomicBool::new(false));
        let stop=flag.clone();let repaint=ctx.clone();
        match thread::Builder::new().name("n1200-monitor".into()).spawn(move||{
            let result=(||->Result<(),String>{
                let mut session=hardware::N1200Monitor::open(&config)?;
                let start=std::time::Instant::now();
                while !stop.load(Ordering::Relaxed){
                    let reading=session.sample()?;
                    if tx.send(Ok((start.elapsed().as_secs_f64(),reading))).is_err(){break;}
                    repaint.request_repaint();
                    for _ in 0..10{if stop.load(Ordering::Relaxed){break;}thread::sleep(Duration::from_millis(100));}
                }
                Ok(())
            })();
            if let Err(e)=result{let _=tx.send(Err(e));}repaint.request_repaint();
        }){
            Ok(_)=>{self.monitor=Some(rx);self.monitor_stop=Some(flag);self.monitor_data.clear();self.novus_report="Identificando N1200…".into();}
            Err(e)=>self.tell(Err(e.to_string()),""),
        }
    }
    fn poll_monitor(&mut self){
        for _ in 0..64{
            let ev=match &self.monitor{Some(rx)=>rx.try_recv(),None=>break};
            match ev{
                Ok(Ok(v))=>{self.monitor_data.push(v);if self.monitor_data.len()>3600{self.monitor_data.remove(0);}self.novus_report="N1200 identificado (ID 48); monitor activo.".into();}
                Ok(Err(e))=>{self.novus_report=format!("ERROR: {e}");self.monitor=None;self.monitor_stop=None;break;}
                Err(TryRecvError::Empty)=>break,
                Err(TryRecvError::Disconnected)=>{self.monitor=None;self.monitor_stop=None;self.novus_report="Monitor detenido; puerto cerrado.".into();break;}
            }
        }
    }
    fn monitor_panel(&mut self,ui:&mut egui::Ui,ctx:&egui::Context){
        card(ui,|ui|{
            ui.heading("N1200 · Telemetría real");
            ui.small("Solo lectura FC03. El programa no controla ni detiene el horno.");
            let active=self.monitor.is_some();
            ui.add_enabled_ui(!active,|ui|{ui.checkbox(&mut self.temperature_confirm,"Confirmo que la entrada del Novus está configurada para medir temperatura.");});
            ui.horizontal(|ui|{
                if ui.add_enabled(!active&&!self.running()&&self.diagnostic.is_none()&&!self.workspace.busy()&&self.temperature_confirm,egui::Button::new("Iniciar monitor")).clicked(){self.start_monitor(ctx);}
                if ui.add_enabled(active,egui::Button::new("Detener monitor")).clicked(){if let Some(flag)=&self.monitor_stop{flag.store(true,Ordering::Relaxed);}}
            });
            ui.label(if active{"Sesión de lectura activa; último dato recibido."}else{"Sin sesión activa; los datos anteriores son históricos."});
            if let Some((_,s))=self.monitor_data.last(){
                let unit=if s.celsius{"°C"}else{"°F"};
                ui.columns(3,|c|{
                    metric(&mut c[0],"PV medida",Some(if s.pv_fault(){"FALLO SENSOR".into()}else{format!("{:.1} {unit}",s.pv)}));
                    metric(&mut c[1],"SP provisional",Some(format!("{:.3} {unit}",s.sp_display_candidate)));
                    metric(&mut c[2],"MV salida",Some(format!("{:.1} %",s.power)));
                });
                ui.label(format!("Firmware {} · Tipo entrada {} · DPPO {} · SP crudo {}",s.firmware,s.input_type,s.dppo,s.sp_raw));
                ui.label(format!("Control {} · Programa {} · Segmento {} · Estados {:04X}/{:04X}/{:04X}",if s.control_enabled(){"habilitado"}else{"deshabilitado"},s.program,s.segment,s.status1,s.status2,s.status3));
                if s.pv_fault(){ui.colored_label(ui.visuals().error_fg_color,"Bits de fallo de PV activos: no utilizar la lectura como temperatura válida.");}
                ui.small("SP provisional según DPPO: comparar con display antes de usar. MV es salida de control, no potencia eléctrica medida.");
                let current_unit=s.celsius;
                let points:Vec<[f64;2]>=self.monitor_data.iter().filter(|(_,s)|!s.pv_fault()&&s.celsius==current_unit).map(|(t,s)|[*t,s.pv]).collect();
                Plot::new("n1200-pv").height(200.).x_axis_label("Tiempo real (s)").y_axis_label(unit).show(ui,|p|{
                    if points.len()==1{p.points(Points::new(points).name("PV"));}
                    else{p.line(Line::new(points).name("PV"));}
                });
            }
        });
    }
    fn instrument_page(&mut self,ui:&mut egui::Ui){
        let busy=self.running()||self.diagnostic.is_some()||self.monitor.is_some()||self.workspace.busy();
        let ctx=ui.ctx().clone();
        ui.heading("Instrumentos");
        ui.label("Diagnóstico real independiente de la simulación. Las sesiones se cierran al terminar. No habilita el ensayo automático ni el horno.");
        ui.add_space(12.);
        ui.columns(2,|cols|{
            card(&mut cols[0],|ui|{
                ui.heading("HP 4284A");ui.label("GPIB / NI-VISA · Windows");
                ui.add_enabled_ui(!busy,|ui|{
                    ui.label("Recurso VISA");if ui.text_edit_singleline(&mut self.visa).changed(){self.hp_report="Configuración modificada; sin probar".into();self.hp_confirm=false;}
                    if ui.button("Identificar instrumento (*IDN?)").clicked(){
                        let resource=self.visa.trim().to_owned();self.launch_diagnostic(&ctx,0,move||hardware::hp_identify(&resource));
                    }
                    ui.separator();
                    ui.label("Medición puntual Cp-D");
                    ui.small("Configurar en el HP: Cp-D, disparo BUS, ASCII, frecuencia y tensión seguras para la muestra. No cambia excitación ni bias; envía disparo.");
                    ui.checkbox(&mut self.hp_confirm,"Confirmo que la muestra y el HP están preparados.");
                    if ui.add_enabled(self.hp_confirm,egui::Button::new("Disparar y leer Cp-D")).clicked(){
                        self.hp_confirm=false;
                        let resource=self.visa.trim().to_owned();
                        self.launch_diagnostic(&ctx,0,move||{
                            let r=hardware::hp_measure(&resource)?;
                            Ok(format!("{}\nFrecuencia: {:.6} Hz\nTensión: {:.6} V\nCp: {:.9e} F ({:.6} pF)\ntan δ: {:.9e}\nRespuesta: {}",r.id,r.frequency_hz,r.voltage_v,r.capacitance_f,r.capacitance_f*1e12,r.tan_delta,r.raw))
                        });
                    }
                });
                ui.separator();ui.strong("Último resultado HP");
                ui.monospace(&self.hp_report);
            });
            card(&mut cols[1],|ui|{
                ui.heading("Novus");ui.label("RS-485 / Modbus RTU · solo función 03");
                ui.add_enabled_ui(!busy,|ui|{
                    ui.horizontal(|ui|{
                        ui.label("Puerto");ui.text_edit_singleline(&mut self.serial);
                    });
                    if ui.button("Enumerar puertos").clicked(){
                        match hardware::ports(){Ok(p)=>{self.ports=p;self.tell(Ok(()),"Puertos enumerados.");},Err(e)=>self.tell(Err(e),"")}
                    }
                    if !self.ports.is_empty(){
                        egui::ComboBox::from_id_salt("serial-ports").selected_text(&self.serial).show_ui(ui,|ui|{for p in &self.ports{ui.selectable_value(&mut self.serial,p.clone(),p);}});
                    }
                    ui.horizontal(|ui|{ui.label("Baud rate");egui::ComboBox::from_id_salt("baud").selected_text(self.baud.to_string()).show_ui(ui,|ui|{for b in [1200,2400,4800,9600,19200,38400,57600,115200]{ui.selectable_value(&mut self.baud,b,b.to_string());}});});
                    ui.horizontal(|ui|{ui.label("Paridad");egui::ComboBox::from_id_salt("parity").selected_text(&self.parity).show_ui(ui,|ui|{for p in ["Sin paridad","Par","Impar"]{ui.selectable_value(&mut self.parity,p.to_owned(),p);}});});
                    ui.horizontal(|ui|{ui.label("Bits de parada (8 datos)");ui.selectable_value(&mut self.stop_bits,1,"1");ui.selectable_value(&mut self.stop_bits,2,"2");});
                    ui.horizontal(|ui|{ui.label("Dirección esclavo");ui.add(egui::DragValue::new(&mut self.slave).range(1..=247));});
                    ui.horizontal(|ui|{ui.label("Registro PDU (base 0)");ui.add(egui::DragValue::new(&mut self.register));});
                    if ui.button("Leer registro").clicked(){let c=self.serial_config();let a=self.register;self.launch_diagnostic(&ctx,1,move||hardware::probe_novus(&c,&[a]));}
                    if ui.button("Identificar (registros 7 y 8)").clicked(){let c=self.serial_config();self.launch_diagnostic(&ctx,1,move||hardware::probe_novus(&c,&[7,8]));}
                    if ui.button("Leer candidatos 0, 1, 2, 30").clicked(){let c=self.serial_config();self.launch_diagnostic(&ctx,1,move||hardware::probe_novus(&c,&[0,1,2,30]));}
                });
                ui.label(RichText::new("Valores crudos u16/i16, sin asumir escala ni significado. No hay escrituras.").color(ui.visuals().warn_fg_color));
                ui.separator();ui.strong("Último resultado Modbus");ui.monospace(&self.novus_report);
            });
        });
        ui.add_space(12.);
        card(ui,|ui|{
            ui.heading("Diagnóstico del sistema");
            self.notice(ui);
            ui.label("Si no responde: cerrar LabVIEW y NI MAX Test Panel, verificar cable/COM, dirección, velocidad, paridad y bits de parada.");
            ui.small("El proyecto original contiene configuraciones serie contradictorias. No se realiza un escaneo automático de direcciones ni escrituras.");
        });
        ui.add_space(12.);self.monitor_panel(ui,&ctx);
    }
    fn results_page(&mut self,ui:&mut egui::Ui){
        ui.heading("Resultados");
        ui.label("Abrí ensayos simulados guardados sin iniciar una adquisición nueva.");
        ui.add_space(10.);
        card(ui,|ui|{
            ui.horizontal(|ui|{ui.label("Carpeta base");ui.text_edit_singleline(&mut self.archive_root);if ui.button("Actualizar").clicked(){
                match storage::archives(std::path::Path::new(self.archive_root.trim())){Ok(d)=>{self.archives=d;self.tell(Ok(()),"Lista actualizada.");},Err(e)=>{self.archives.clear();self.tell(Err(e),"");}}
            }});
            egui::ScrollArea::vertical().id_salt("archive-list").max_height(120.).show(ui,|ui|{
                for path in &self.archives{
                    let display=path.to_string_lossy();
                    if ui.selectable_label(self.archive_path==display.as_ref(),path.file_name().unwrap_or_default().to_string_lossy()).clicked(){self.archive_path=display.into_owned();}
                }
            });
            ui.label("Carpeta del ensayo (también se puede pegar la ruta)");
            ui.horizontal(|ui|{
                ui.text_edit_singleline(&mut self.archive_path);
                if ui.add_enabled(!self.running(),egui::Button::new("Abrir ensayo")).clicked(){
                    let dir=PathBuf::from(self.archive_path.trim());
                    match storage::load_archive(&dir){
                        Ok(a)=>{self.data=a.sweeps;self.freqs=a.frequencies;self.select_defaults();self.total=self.data.len();self.sweep_index=self.data.len()-1;self.follow=true;self.axis=if self.total==1{Axis::Frequency}else{Axis::Temperature};self.dir=Some(dir);self.archived=true;self.status=format!("Archivo · {}",a.status.lines().next().unwrap_or("SIN ESTADO"));self.error=false;self.tell(Ok(()),"Ensayo abierto. Podés explorar sus gráficas en Adquisición.");},
                        Err(e)=>self.tell(Err(e),""),
                    }
                }
            });
        });
        ui.add_space(10.);
        card(ui,|ui|{
            ui.heading("Exportar");
            ui.label("CSV original o convertido, LVM experimental y gráfica vectorial SVG.");
            ui.label("Ruta de destino (se crea un archivo nuevo)");
            ui.text_edit_singleline(&mut self.export_path);
            let path=PathBuf::from(self.export_path.trim());
            let available=!self.running()&&!self.data.is_empty();
            ui.horizontal_wrapped(|ui|{
                if ui.add_enabled(available&&self.dir.is_some(),egui::Button::new("CSV original")).clicked(){
                    if let Some(dir)=&self.dir{let r=storage::export_csv(&dir.join("original.csv"),&path.with_extension("csv"));self.tell(r,"CSV exportado.");}
                }
                if ui.add_enabled(available&&self.dir.is_some(),egui::Button::new("CSV convertido")).clicked(){
                    if let Some(dir)=&self.dir{let r=storage::export_csv(&dir.join("convertido.csv"),&path.with_extension("csv"));self.tell(r,"CSV exportado.");}
                }
                if ui.add_enabled(available,egui::Button::new("LVM experimental")).clicked(){let r=storage::export_lvm(&path.with_extension("lvm"),&self.data);self.tell(r,"LVM experimental exportado; verificar compatibilidad en LabVIEW.");}
            });
            ui.horizontal_wrapped(|ui|{
                ui.label("Gráfica SVG");
                egui::ComboBox::from_id_salt("export-property").selected_text(property_name(self.export_property)).show_ui(ui,|ui|{for i in 0..3{ui.selectable_value(&mut self.export_property,i,property_name(i));}});
                if ui.add_enabled(available,egui::Button::new("Exportar SVG")).clicked(){
                    let series=self.series(self.export_property);
                    let r=storage::export_svg(&path.with_extension("svg"),property_name(self.export_property),self.x_label(),self.y_label(self.export_property).as_str(),&series);
                    self.tell(r,"SVG guardado con las series y escalas seleccionadas.");
                }
            });
            ui.small("SVG reproduce los datos y escalas seleccionados, no el zoom de pantalla. Los archivos de destino no se sobrescriben.");
            self.notice(ui);
        });
        ui.add_space(10.);
        if let Some(dir)=&self.dir{ui.label(format!("Ensayo cargado: {}",dir.display()));}
        if let Some(s)=self.data.get(self.sweep_index){
            ui.heading(format!("Barrido seleccionado · {:.2} °C",s.point.temperature_c));
            egui::ScrollArea::vertical().id_salt("data-table").max_height(260.).show(ui,|ui|{
                egui::Grid::new("readings").striped(true).num_columns(5).show(ui,|ui|{
                    for h in ["f (Hz)","Cp (F)","ε′","tan δ","ε″"]{ui.strong(h);}ui.end_row();
                    for r in &s.readings{for v in [r.frequency,r.cp,r.epsilon_real,r.tan_delta,r.epsilon_loss]{ui.monospace(format!("{v:.6e}"));}ui.end_row();}
                });
            });
        }
    }
    fn overview(&mut self,ui:&mut egui::Ui,ctx:&egui::Context){
        let running=self.running();
        card(ui,|ui|{
            ui.heading("Ensayo");
            ui.label(if self.archived{"Archivo de simulación abierto"}else if self.s.mode==Mode::Thermal{"Ciclo térmico"}else{"Barrido de frecuencias"});
            ui.add_space(6.);
            if !self.archived{
                if self.s.mode==Mode::Thermal{
                    ui.label(format!("{:.1} → {:.1} °C",self.s.profile.minimum_c,self.s.profile.maximum_c));
                    ui.label(format!("Subida {:.2} · bajada {:.2} °C/min",self.s.profile.heating_c_min,self.s.profile.cooling_c_min));
                }
                ui.label(format!("{} — {}",frequency_label(self.s.f_min),frequency_label(self.s.f_max)));
                ui.label(format!("Tensión de referencia: {:.2} V",self.s.voltage));
            }
            ui.add_space(8.);
            if ui.add_enabled(!running&&!self.real&&self.diagnostic.is_none()&&self.monitor.is_none()&&!self.workspace.busy(),egui::Button::new(RichText::new("▶  Iniciar ensayo").strong()).fill(Color32::from_rgb(24,107,86)).min_size(egui::vec2(ui.available_width(),36.))).clicked(){self.start(ctx);}
            if ui.add_enabled(running,egui::Button::new(RichText::new("■  Detener").strong()).min_size(egui::vec2(ui.available_width(),34.))).clicked(){self.stop();}
            if ui.add_enabled(!running,egui::Button::new("Editar configuración")).clicked(){self.tab=Tab::Configuration;}
            if self.real{ui.colored_label(ui.visuals().warn_fg_color,"Modo real bloqueado.");}
        });
        ui.add_space(10.);
        card(ui,|ui|{
            ui.heading("Adquisición");
            ui.label(if running{"En curso"}else if self.archived{"Lectura de archivo"}else{"Motor disponible"});
            let n=self.data.len();let ratio=if self.total==0{0.}else{n as f32/self.total as f32};
            ui.add(egui::ProgressBar::new(ratio).text(format!("{n} / {} barridos",self.total)));
            if self.error{ui.colored_label(ui.visuals().error_fg_color,&self.status);}else{ui.label(&self.status);}
            ui.small("Guardado por barrido completo.");
            if let Some(dir)=&self.dir{ui.small(dir.display().to_string());}
        });
        ui.add_space(10.);
        card(ui,|ui|{
            ui.heading("Instrumentos");
            ui.label("HP 4284A · VISA offline");
            ui.label("Novus · Modbus offline");
            ui.small("Sin control físico ni señales reales.");
        });
    }
    fn chart_controls(&mut self,ui:&mut egui::Ui){
        card(ui,|ui|{
            ui.horizontal_wrapped(|ui|{
                ui.strong("Análisis");
                ui.selectable_value(&mut self.axis,Axis::Temperature,"Temperatura");
                ui.selectable_value(&mut self.axis,Axis::Frequency,"Frecuencia");
                if self.axis==Axis::Frequency{ui.checkbox(&mut self.log_x,"X log₁₀");}
                ui.checkbox(&mut self.log_y,"Y log₁₀");
            });
            if self.axis==Axis::Temperature&&!self.freqs.is_empty(){
                ui.horizontal_wrapped(|ui|{
                    ui.label("Frecuencias:");
                    if ui.button("Selección típica").clicked(){self.select_defaults();}
                    if ui.button("Ninguna").clicked(){self.selected.fill(false);}
                    ui.label(format!("{} seleccionadas · máximo 12",self.selected.iter().filter(|v|**v).count()));
                });
                egui::ScrollArea::vertical().id_salt("freq-picker").max_height(75.).show(ui,|ui|{
                    ui.horizontal_wrapped(|ui|{
                        let mut count=self.selected.iter().filter(|v|**v).count();
                        for(i,f)in self.freqs.iter().enumerate(){
                            let old=self.selected[i];
                            if ui.add_enabled(old||count<12,egui::Checkbox::new(&mut self.selected[i],frequency_label(*f))).changed(){if self.selected[i]{count+=1;}else{count-=1;}}
                        }
                    });
                });
                ui.horizontal_wrapped(|ui|{ui.checkbox(&mut self.heating,"Calentamiento");ui.checkbox(&mut self.hold,"Meseta");ui.checkbox(&mut self.cooling,"Enfriamiento");});
            }
            if self.axis==Axis::Frequency&&!self.data.is_empty(){
                ui.horizontal_wrapped(|ui|{
                    ui.checkbox(&mut self.follow,"Último barrido");
                    if self.follow{self.sweep_index=self.data.len()-1;}else{ui.add(egui::Slider::new(&mut self.sweep_index,0..=self.data.len()-1).text("Barrido"));}
                    let s=&self.data[self.sweep_index];ui.label(format!("{:.2} °C · {}",s.point.temperature_c,phase_name(s.point.phase)));
                });
            }
            ui.small("Zoom con rueda · arrastrar para desplazar · doble clic para restaurar · cursor para coordenadas.");
        });
    }
    fn x_label(&self)->&'static str{if self.axis==Axis::Temperature{"Temperatura (°C)"}else if self.log_x{"log₁₀(f / Hz)"}else{"Frecuencia (Hz)"}}
    fn y_label(&self,i:usize)->String{if self.log_y{format!("log₁₀({})",property_name(i))}else{property_name(i).into()}}
    fn series(&self,index:usize)->Vec<Series>{
        let mut result=vec![];
        let y=|r:&Reading|{let v=match index{0=>r.epsilon_real,1=>r.tan_delta,_=>r.epsilon_loss};if self.log_y{if v>0.{Some(v.log10())}else{None}}else if v.is_finite(){Some(v)}else{None}};
        if self.axis==Axis::Temperature{
            for (i,&f) in self.freqs.iter().enumerate(){
                if !self.selected.get(i).copied().unwrap_or(false){continue;}
                for (phase,enabled) in [(Phase::Heating,self.heating),(Phase::Hold,self.hold),(Phase::Cooling,self.cooling)]{
                    if !enabled{continue;}
                    let points:Vec<_>=self.data.iter().filter(|s|s.point.phase==phase).filter_map(|s|s.readings.get(i).and_then(|r|y(r).map(|v|[s.point.temperature_c,v]))).collect();
                    if !points.is_empty(){result.push(Series{label:format!("{} · {}",frequency_label(f),phase_name(phase)),color:PALETTE[i%PALETTE.len()],points});}
                }
            }
        }else if let Some(s)=self.data.get(self.sweep_index){
            let points=s.readings.iter().filter_map(|r|y(r).map(|v|[if self.log_x{r.frequency.log10()}else{r.frequency},v])).collect::<Vec<_>>();
            if !points.is_empty(){result.push(Series{label:format!("{:.2} °C",s.point.temperature_c),color:PALETTE[0],points});}
        }
        result
    }
    fn dashboard(&mut self,ui:&mut egui::Ui){
        let last=self.data.last();
        ui.columns(4,|cols|{
            metric(&mut cols[0],"TEMPERATURA",last.map(|s|format!("{:.2} °C",s.point.temperature_c)));
            metric(&mut cols[1],"SETPOINT VIRTUAL",last.map(|s|format!("{:.2} °C",s.setpoint)));
            metric(&mut cols[2],"POTENCIA SINTÉTICA",last.map(|s|format!("{:.0} %",s.power)));
            metric(&mut cols[3],"TIEMPO VIRTUAL",last.map(|s|format!("{:.1} min",s.point.elapsed_min)));
        });
        ui.add_space(10.);
        self.chart_controls(ui);ui.add_space(10.);
        self.plot(ui,0,"epsilon-real",235.);
        ui.add_space(10.);
        if ui.available_width()>700.{
            ui.columns(2,|cols|{self.plot(&mut cols[0],1,"loss-tangent",200.);self.plot(&mut cols[1],2,"epsilon-loss",200.);});
        }else{self.plot(ui,1,"loss-tangent",200.);self.plot(ui,2,"epsilon-loss",200.);}
        ui.add_space(10.);
        card(ui,|ui|{
            ui.strong("Perfil térmico");
            let temp:PlotPoints=self.data.iter().map(|s|[s.point.elapsed_min,s.point.temperature_c]).collect();
            Plot::new("thermal-history").height(155.).x_axis_label("Tiempo virtual (min)").y_axis_label("Temperatura (°C)").show(ui,|p|{p.line(Line::new(temp).name("Temperatura").color(Color32::from_rgb(36,160,190)));});
        });
    }
    fn plot(&self,ui:&mut egui::Ui,index:usize,id:&str,height:f32){
        card(ui,|ui|{
            ui.horizontal(|ui|{ui.strong(property_name(index));if self.log_y{ui.small("Escala logarítmica");}});
            let series=self.series(index);
            if series.is_empty(){ui.small("Sin datos para la selección actual.");}
            let plot_id=format!("{id}-{}-{}-{}",self.axis==Axis::Temperature,self.log_x,self.log_y);
            Plot::new(plot_id).height(height).x_axis_label(self.x_label()).y_axis_label(self.y_label(index)).legend(Legend::default()).show(ui,|p|{
                for s in series{
                    let [r,g,b]=s.color;let color=Color32::from_rgb(r,g,b);
                    if s.points.len()==1{p.points(Points::new(s.points).name(s.label).color(color).radius(3.));}
                    else{p.line(Line::new(s.points).name(s.label).color(color).width(1.8));}
                }
            });
        });
    }
}
impl eframe::App for Panel{
    fn update(&mut self,ctx:&egui::Context,_frame:&mut eframe::Frame){
        self.poll();self.poll_diagnostic();self.poll_monitor();self.workspace.poll();if self.running()||self.diagnostic.is_some()||self.monitor.is_some()||self.workspace.busy(){ctx.request_repaint_after(Duration::from_millis(33));}
        egui::TopBottomPanel::top("header").show(ctx,|ui|{
            ui.add_space(5.);
            ui.horizontal_wrapped(|ui|{
                ui.label(RichText::new("LCR Studio").size(24.).strong());
                ui.label("HP 4284A  /  Novus");
                ui.colored_label(ui.visuals().warn_fg_color,if self.workspace.real_active(){"● ADQUISICIÓN REAL EXPERIMENTAL"}else{"● SIMULACIÓN / DIAGNÓSTICO"});
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                    if ui.button(if self.dark{"Tema claro"}else{"Tema oscuro"}).clicked(){self.dark=!self.dark;theme(ctx,self.dark);}
                    ui.small("v1.0 RC1");
                });
            });
            ui.add_space(5.);
            ui.horizontal_wrapped(|ui|{
                for(tab,label)in[(Tab::Acquisition,"01  Adquisición"),(Tab::Configuration,"02  Configuración"),(Tab::Instruments,"03  Instrumentos"),(Tab::Results,"04  Resultados"),(Tab::Programs,"05  Programas"),(Tab::Real,"06  Ensayo real")]{
                    if ui.selectable_label(self.tab==tab,RichText::new(label).size(15.)).clicked(){self.tab=tab;self.notice.clear();}
                }
            });
            ui.add_space(5.);
        });
        egui::TopBottomPanel::bottom("statusbar").show(ctx,|ui|{
            ui.horizontal_wrapped(|ui|{
                ui.label(if self.running(){"● Motor en ejecución"}else{"● Motor disponible"});
                ui.separator();ui.label(if self.archived{"Archivo de simulación"}else{"Datos sintéticos"});
                ui.separator();ui.label(if self.monitor.is_some(){"Monitor N1200 activo"}else if self.diagnostic.is_some(){"Diagnóstico hardware en curso"}else{"Sesiones de diagnóstico cerradas"});
            });
        });
        if self.tab==Tab::Acquisition{
            egui::SidePanel::left("overview").resizable(true).default_width(270.).width_range(240.0..=380.0).show(ctx,|ui|{
                egui::ScrollArea::vertical().show(ui,|ui|self.overview(ui,ctx));
            });
        }
        egui::CentralPanel::default().show(ctx,|ui|{
            egui::ScrollArea::vertical().id_salt(match self.tab{Tab::Acquisition=>"acq-scroll",Tab::Configuration=>"config-scroll",Tab::Instruments=>"instruments-scroll",Tab::Results=>"results-scroll",Tab::Programs=>"programs-scroll",Tab::Real=>"real-scroll"}).show(ui,|ui|{
                match self.tab{
                    Tab::Acquisition=>self.dashboard(ui),
                    Tab::Configuration=>{ui.columns(2,|cols|{card(&mut cols[0],|ui|self.controls(ui,ctx));self.profiles(&mut cols[1]);});}
                    Tab::Instruments=>self.instrument_page(ui),
                    Tab::Results=>self.results_page(ui),
                    Tab::Programs=>{
                        let c=self.serial_config();let profile=self.s.profile;
                        let blocked=self.running()||self.diagnostic.is_some()||self.monitor.is_some();
                        self.workspace.programs(ui,ctx,c,profile,blocked);
                    }
                    Tab::Real=>{
                        let settings=self.settings();let serial=self.serial_config();let resource=self.visa.clone();
                        let blocked=self.running()||self.diagnostic.is_some()||self.monitor.is_some();
                        self.workspace.real_page(ui,ctx,settings,serial,resource,blocked);
                    },
                }
            });
        });
    }
}
const PALETTE:[[u8;3];12]=[[0,154,192],[213,130,46],[145,103,208],[36,163,116],[224,91,118],[76,131,230],[156,140,52],[196,93,181],[52,165,168],[166,119,82],[105,149,65],[154,145,187]];
fn property_name(i:usize)->&'static str{match i{0=>"Permitividad ε′",1=>"Tangente de pérdidas · tan δ",_=>"Permitividad ε″"}}
fn phase_name(phase:Phase)->&'static str{match phase{Phase::Heating=>"Calentamiento",Phase::Hold=>"Meseta / fija",Phase::Cooling=>"Enfriamiento"}}
fn frequency_label(f:f64)->String{if f>=1e6{format!("{:.3} MHz",f/1e6)}else if f>=1000.{format!("{:.3} kHz",f/1000.)}else{format!("{:.2} Hz",f)}}
fn card(ui:&mut egui::Ui,body:impl FnOnce(&mut egui::Ui)){
    let fill=if ui.visuals().dark_mode{Color32::from_rgb(29,36,46)}else{Color32::from_rgb(255,255,255)};
    egui::Frame::group(ui.style()).fill(fill).inner_margin(egui::Margin::same(12)).show(ui,|ui|{ui.set_min_width(ui.available_width());body(ui);});
}
fn section(ui:&mut egui::Ui,label:&str){ui.add_space(8.);ui.separator();ui.add_space(5.);ui.label(RichText::new(label).strong().color(if ui.visuals().dark_mode{Color32::from_rgb(120,199,220)}else{Color32::from_rgb(0,99,135)}));}
fn number(ui:&mut egui::Ui,label:&str,value:&mut f64,speed:f64){ui.horizontal(|ui|{ui.add_sized([145.,22.],egui::Label::new(label));ui.add_sized([115.,24.],egui::DragValue::new(value).speed(speed));});}
fn metric(ui:&mut egui::Ui,label:&str,value:Option<String>){card(ui,|ui|{ui.small(label);ui.label(RichText::new(value.unwrap_or_else(||"—".into())).size(23.).strong());});}
fn theme(ctx:&egui::Context,dark:bool){
    let mut style=(*ctx.style()).clone();
    style.visuals=if dark{egui::Visuals::dark()}else{egui::Visuals::light()};
    style.visuals.panel_fill=if dark{Color32::from_rgb(17,21,28)}else{Color32::from_rgb(237,241,246)};
    style.visuals.window_fill=if dark{Color32::from_rgb(29,36,46)}else{Color32::WHITE};
    style.visuals.selection.bg_fill=if dark{Color32::from_rgb(27,84,103)}else{Color32::from_rgb(185,225,240)};
    style.spacing.item_spacing=egui::vec2(8.,7.);
    style.spacing.button_padding=egui::vec2(10.,6.);
    ctx.set_style(style);
}
