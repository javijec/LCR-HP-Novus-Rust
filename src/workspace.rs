//! Experimental hardware workspace separated from offline acquisition.
use eframe::egui::{self,Color32,RichText};
use egui_plot::{Plot,Line,Points,Legend};
use lcr_rust::{acquisition::{Settings,Mode},hardware::{self,SerialConfig,ProgramRaw},recipe::{Recipe,Segment},real::{self,Config,Data,Outcome},thermal::Profile};
use std::{path::{Path,PathBuf},io::Write,sync::{Arc,atomic::{AtomicBool,Ordering},mpsc::{self,Receiver,TryRecvError}},thread};
enum Event{Data(Data),Done(Result<Outcome,String>)}
pub struct Workspace{
    recipe:Recipe,recipe_path:String,slot:u16,backup:Option<ProgramRaw>,backup_path:String,backup_rx:Option<Receiver<Result<ProgramRaw,String>>>,program_status:String,
    synchronized:bool,confirmed:bool,step:f64,min:f64,max:f64,max_sweeps:usize,max_minutes:f64,
    rx:Option<Receiver<Event>>,stop:Option<Arc<AtomicBool>>,data:Vec<Data>,status:String,error:bool,dir:Option<PathBuf>,
    sweep:usize,property:usize,axis_temperature:bool,frequency_index:usize,export_path:String,
}
impl Default for Workspace{
    fn default()->Self{Self{recipe:Recipe::default(),recipe_path:"rampa.recipe".into(),slot:1,backup:None,backup_path:"novus-programa.txt".into(),backup_rx:None,program_status:"Editor local; no hay escrituras al horno.".into(),
        synchronized:false,confirmed:false,step:5.,min:20.,max:500.,max_sweeps:100,max_minutes:120.,
        rx:None,stop:None,data:vec![],status:"Listo para validación experimental".into(),error:false,dir:None,sweep:1,property:0,axis_temperature:false,frequency_index:0,export_path:"real-resultado.svg".into()}}
}
impl Drop for Workspace{fn drop(&mut self){if let Some(s)=&self.stop{s.store(true,Ordering::Relaxed);}}}
impl Workspace{
    pub fn busy(&self)->bool{self.rx.is_some()||self.backup_rx.is_some()}
    pub fn real_active(&self)->bool{self.rx.is_some()}
    pub fn poll(&mut self){
        let backup_event=self.backup_rx.as_ref().map(|r|r.try_recv());
        match backup_event{
            Some(Ok(Ok(b)))=>{self.program_status=format!("Programa {} leído, valores crudos.",b.slot);self.backup=Some(b);self.backup_rx=None;}
            Some(Ok(Err(e)))=>{self.program_status=e;self.backup_rx=None;}
            Some(Err(TryRecvError::Disconnected))=>{self.program_status="Lectura interrumpida".into();self.backup_rx=None;}
            _=>{}
        }
        for _ in 0..256{
            let event=match &self.rx{Some(r)=>r.try_recv(),None=>break};
            match event{
                Ok(Event::Data(d))=>{self.sweep=d.sweep;self.data.push(d);}
                Ok(Event::Done(r))=>{
                    self.rx=None;self.stop=None;
                    match r{Ok(r)=>{self.dir=Some(r.path);self.status=format!("{} · {} registros. Horno no controlado.",if r.stopped{"Detenido"}else{"Finalizado"},r.rows);self.error=false;},Err(e)=>{self.status=e;self.error=true;}}
                    break;
                }
                Err(TryRecvError::Empty)=>break,
                Err(TryRecvError::Disconnected)=>{self.rx=None;self.stop=None;self.status="Trabajador interrumpido; revisar archivos. Horno no controlado.".into();self.error=true;break;}
            }
        }
    }
    pub fn programs(&mut self,ui:&mut egui::Ui,ctx:&egui::Context,serial:SerialConfig,profile:Profile,blocked:bool){
        ui.heading("Programas térmicos · Novus N1200");
        ui.label("Diseño local de hasta nueve rampas o mesetas, y lectura de los 20 programas del controlador.");
        ui.add_space(10.);
        ui.columns(2,|cols|{
            super::card(&mut cols[0],|ui|{
                ui.heading("Editor de receta");
                if ui.button("Importar perfil de Configuración").clicked(){match Recipe::from_profile(profile){Ok(r)=>self.recipe=r,Err(e)=>self.program_status=e}}
                super::number(ui,"Inicial (°C)",&mut self.recipe.initial_c,1.);
                let mut delete=None;let mut previous=self.recipe.initial_c;
                egui::Grid::new("recipe-grid").striped(true).show(ui,|ui|{
                    for s in ["#","Objetivo °C","Tiempo min","°C/min",""]{ui.strong(s);}ui.end_row();
                    let count=self.recipe.segments.len();
                    for(i,s)in self.recipe.segments.iter_mut().enumerate(){
                        ui.label((i+1).to_string());ui.add(egui::DragValue::new(&mut s.target_c).speed(1.));
                        ui.add(egui::DragValue::new(&mut s.minutes).speed(1.));
                        ui.label(if s.minutes>0.{format!("{:.3}",(s.target_c-previous)/s.minutes)}else{"—".into()});
                        if ui.add_enabled(count>1,egui::Button::new("Eliminar")).clicked(){delete=Some(i);}
                        previous=s.target_c;ui.end_row();
                    }
                });
                if let Some(i)=delete{self.recipe.segments.remove(i);}
                if ui.add_enabled(self.recipe.segments.len()<9,egui::Button::new("+ Segmento")).clicked(){self.recipe.segments.push(Segment{target_c:previous,minutes:10.});}
                ui.separator();ui.label("Archivo local");ui.text_edit_singleline(&mut self.recipe_path);
                ui.horizontal_wrapped(|ui|{
                    if ui.button("Guardar receta").clicked(){self.program_status=match self.recipe.save(Path::new(self.recipe_path.trim())){Ok(())=>"Receta guardada".into(),Err(e)=>e};}
                    if ui.button("Cargar receta").clicked(){match Recipe::load(Path::new(self.recipe_path.trim())){Ok(r)=>{self.recipe=r;self.program_status="Receta cargada".into();},Err(e)=>self.program_status=e}}
                });
            });
            super::card(&mut cols[1],|ui|{
                ui.heading("Previsualización");
                match self.recipe.preview(){
                    Ok(p)=>{ui.label(format!("Duración nominal: {:.2} min",p.last().unwrap()[0]));
                        Plot::new("recipe-preview").height(300.).x_axis_label("Tiempo (min)").y_axis_label("Consigna (°C)").show(ui,|pui|pui.line(Line::new(p).name("Receta local")));
                    }
                    Err(e)=>{ui.colored_label(ui.visuals().error_fg_color,e);}
                }
                ui.small("La duración real depende de tolerancia, control y capacidad del horno. El gráfico no es una garantía de temperatura.");
            });
        });
        ui.add_space(12.);
        super::card(ui,|ui|{
            ui.heading("Programas almacenados · solo lectura");
            ui.horizontal_wrapped(|ui|{
                ui.label("Programa");ui.add(egui::DragValue::new(&mut self.slot).range(1..=20));
                if ui.add_enabled(!blocked&&!self.busy(),egui::Button::new("Leer programa del N1200")).clicked(){
                    let(tx,rx)=mpsc::channel();let slot=self.slot;let repaint=ctx.clone();
                    match thread::Builder::new().name("read-recipe".into()).spawn(move||{let _=tx.send(hardware::read_program(&serial,slot));repaint.request_repaint();}){
                        Ok(_)=>{self.backup_rx=Some(rx);self.program_status="Leyendo registros directos…".into();},
                        Err(e)=>self.program_status=e.to_string(),
                    }
                }
            });
            if let Some(b)=&self.backup{
                ui.label(format!("Programa {} · base tiempo {} · DPPO {} · unidad {} · tolerancia {} · enlace {}",b.slot,b.time_base,b.dppo,b.unit,b.tolerance,b.link));
                egui::Grid::new("raw-program").striped(true).show(ui,|ui|{
                    for h in ["Segmento","SP crudo inicial","SP crudo final","Duración cruda","Evento"]{ui.strong(h);}ui.end_row();
                    for i in 0..9{ui.label((i+1).to_string());ui.monospace(b.setpoints[i].to_string());ui.monospace(b.setpoints[i+1].to_string());ui.monospace(b.times[i].to_string());ui.monospace(b.events[i].to_string());ui.end_row();}
                });
                ui.horizontal_wrapped(|ui|{
                    ui.text_edit_singleline(&mut self.backup_path);
                    if ui.button("Guardar respaldo crudo").clicked(){
                        let r=(||->std::io::Result<()>{let mut f=std::fs::OpenOptions::new().write(true).create_new(true).open(self.backup_path.trim())?;writeln!(f,"N1200 RAW BACKUP / READ ONLY\n{b:#?}")?;f.flush()})();
                        self.program_status=match r{Ok(())=>"Respaldo guardado".into(),Err(e)=>e.to_string()};
                    }
                });
            }
            ui.label(&self.program_status);
            ui.colored_label(ui.visuals().warn_fg_color,"Carga de programas, arranque y parada del horno por software: bloqueados hasta validar escala, firmware, límites y protección independiente.");
        });
    }
    fn start(&mut self,ctx:&egui::Context,c:Config){
        if self.busy()||!self.confirmed{return;}
        if let Err(e)=c.validate(){self.status=e;self.error=true;return;}
        let(tx,rx)=mpsc::channel();let stop=Arc::new(AtomicBool::new(false));let flag=stop.clone();let repaint=ctx.clone();
        match thread::Builder::new().name("real-acquisition".into()).spawn(move||{
            let r=real::run(c,&flag,|d|{if tx.send(Event::Data(d)).is_err(){flag.store(true,Ordering::Relaxed);}repaint.request_repaint();});
            let _=tx.send(Event::Done(r));repaint.request_repaint();
        }){
            Ok(_)=>{self.rx=Some(rx);self.stop=Some(stop);self.data.clear();self.dir=None;self.sweep=1;self.frequency_index=0;self.status="Adquisición experimental en curso".into();self.error=false;self.confirmed=false;}
            Err(e)=>{self.status=e.to_string();self.error=true;}
        }
    }
    pub fn real_page(&mut self,ui:&mut egui::Ui,ctx:&egui::Context,mut settings:Settings,serial:SerialConfig,resource:String,blocked:bool){
        ui.heading("Adquisición real · validación de laboratorio");
        ui.colored_label(ui.visuals().warn_fg_color,"El horno se opera localmente. Detener adquisición NO detiene el horno.");
        ui.label("HP 4284A: Windows + VISA; Novus opcional para sincronización. No se mezcla con datos simulados.");
        settings.mode=Mode::Frequency;
        let active=self.real_active();
        ui.add_space(10.);
        super::card(ui,|ui|{
            ui.add_enabled_ui(!active&&!blocked&&!self.busy(),|ui|{
                ui.horizontal_wrapped(|ui|{
                    ui.selectable_value(&mut self.synchronized,false,"Barrido HP único");
                    ui.selectable_value(&mut self.synchronized,true,"Barridos sincronizados con temperatura");
                });
                ui.label(format!("VISA: {resource} · rango {:.2}–{:.2} Hz · límite excitación {:.3} V",settings.f_min,settings.f_max,settings.voltage));
                ui.label("Frecuencias, geometría, tensión límite y carpeta se editan en Configuración; VISA/COM en Instrumentos.");
                if self.synchronized{
                    ui.label(format!("Novus: {} · {} bps · esclavo {}",serial.port,serial.baud,serial.slave));
                    super::number(ui,"Paso de PV (°C)",&mut self.step,0.1);
                    super::number(ui,"PV mínima (°C)",&mut self.min,1.);
                    super::number(ui,"PV máxima (°C)",&mut self.max,1.);
                    ui.horizontal(|ui|{ui.label("Máx. barridos");ui.add(egui::DragValue::new(&mut self.max_sweeps).range(1..=10000));});
                    ui.small("Primero mide de inmediato; después, cuando |PV − última PV de inicio| alcanza el paso.");
                }
                super::number(ui,"Máx. duración (min)",&mut self.max_minutes,1.);
                ui.checkbox(&mut self.confirmed,"Confirmo configuración Cp-D/BUS/ASCII, excitación y bias seguros, muestra conectada y, si uso Novus, entrada térmica en °C con protección independiente del horno.");
                ui.small("Se cambia solo la frecuencia del HP. Se registra la frecuencia devuelta por el instrumento. Límites PV protegen la adquisición, no el horno.");
            });
            let c=Config{settings,resource,novus:if self.synchronized{Some(serial)}else{None},temperature_step:self.step,minimum_c:self.min,maximum_c:self.max,max_sweeps:if self.synchronized{self.max_sweeps}else{1},max_minutes:self.max_minutes};
            let validation=c.validate();
            if let Err(e)=&validation{ui.colored_label(ui.visuals().error_fg_color,e);}
            ui.horizontal_wrapped(|ui|{
                if ui.add_enabled(!active&&!blocked&&!self.busy()&&self.confirmed&&validation.is_ok(),egui::Button::new(RichText::new("Iniciar adquisición REAL").strong()).fill(Color32::from_rgb(24,107,86))).clicked(){self.start(ctx,c);}
                if ui.add_enabled(active,egui::Button::new("Detener adquisición")).clicked(){if let Some(f)=&self.stop{f.store(true,Ordering::Relaxed);}self.status="Deteniendo tras la operación actual…".into();}
            });
            if self.error{ui.colored_label(ui.visuals().error_fg_color,&self.status);}else{ui.label(&self.status);}
            ui.label(format!("{} registros",self.data.len()));
            if let Some(path)=&self.dir{ui.label(path.display().to_string());}
        });
        ui.add_space(10.);
        if let Some(d)=self.data.last(){ui.columns(4,|cols|{
            super::metric(&mut cols[0],"FRECUENCIA REAL",Some(format!("{:.3} Hz",d.frequency_hz)));
            super::metric(&mut cols[1],"PV ANTES / DESPUÉS",Some(match(d.before,d.after){(Some(a),Some(b))=>format!("{a:.1} / {b:.1} °C"),_=>"Sin Novus".into()}));
            super::metric(&mut cols[2],"Cp",Some(format!("{:.3} pF",d.cp*1e12)));
            super::metric(&mut cols[3],"tan δ",Some(format!("{:.5}",d.tan_delta)));
        });}
        ui.add_space(10.);
        let freqs:Vec<f64>=self.data.iter().take_while(|d|d.sweep==1).map(|d|d.requested_hz).collect();
        let max_sweep=self.data.last().map(|d|d.sweep).unwrap_or(1);
        super::card(ui,|ui|{
            ui.horizontal_wrapped(|ui|{
                ui.selectable_value(&mut self.axis_temperature,false,"vs. frecuencia");
                ui.selectable_value(&mut self.axis_temperature,true,"vs. temperatura");
                egui::ComboBox::from_id_salt("real-property").selected_text(property(self.property)).show_ui(ui,|ui|{for i in 0..3{ui.selectable_value(&mut self.property,i,property(i));}});
            });
            if self.axis_temperature&&!freqs.is_empty(){
                self.frequency_index=self.frequency_index.min(freqs.len()-1);
                egui::ComboBox::from_id_salt("real-freq").selected_text(format!("{:.3} Hz nominal",freqs[self.frequency_index])).show_ui(ui,|ui|{for(i,f)in freqs.iter().enumerate(){ui.selectable_value(&mut self.frequency_index,i,format!("{f:.3} Hz nominal"));}});
                ui.small("Temperatura representada: PV anterior a la lectura. CSV conserva ambas PV.");
            }else{ui.add(egui::Slider::new(&mut self.sweep,1..=max_sweep).text("Barrido"));}
            let points:Vec<[f64;2]>=self.data.iter().filter_map(|d|{
                let y=match self.property{0=>d.epsilon_real,1=>d.tan_delta,_=>d.epsilon_loss};
                if self.axis_temperature{if freqs.get(self.frequency_index).copied()!=Some(d.requested_hz){return None;}d.before.map(|t|[t,y])}
                else if d.sweep==self.sweep{Some([d.frequency_hz.log10(),y])}else{None}
            }).collect();
            let x=if self.axis_temperature{"PV antes (°C)"}else{"log₁₀(f / Hz)"};
            Plot::new(format!("real-plot-{}-{}",self.axis_temperature,self.property)).height(320.).x_axis_label(x).y_axis_label(property(self.property)).legend(Legend::default()).show(ui,|p|{
                if points.len()==1{p.points(Points::new(points.clone()).name("REAL"));}
                else{p.line(Line::new(points.clone()).name("REAL"));}
            });
            ui.small("Los archivos CSV originales y convertidos se guardan automáticamente. No se exporta como simulación ni LVM hasta validar formatos reales.");
        });
    }
}
fn property(i:usize)->&'static str{match i{0=>"ε′",1=>"tan δ",_=>"ε″"}}
