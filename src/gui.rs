//! Native front panel. Simulation is the only enabled backend.
use eframe::egui::{self,Color32,RichText};
use egui_plot::{Legend,Line,Plot,PlotPoints,Points};
use lcr_rust::{acquisition::{self,Mode,Settings,Summary,Sweep,Reading},dielectric::Geometry,thermal::Phase};
use std::{path::PathBuf,sync::{Arc,atomic::{AtomicBool,Ordering},mpsc::{self,Receiver,TryRecvError}},thread,time::Duration};

pub fn launch()->eframe::Result<()> {
    let options=eframe::NativeOptions{viewport:egui::ViewportBuilder::default().with_inner_size([1280.,850.]).with_min_inner_size([860.,560.]),..Default::default()};
    eframe::run_native("LCR a T | HP 4284A + Novus",options,Box::new(|cc|{
        cc.egui_ctx.set_visuals(egui::Visuals::dark());Ok(Box::new(Panel::default()))
    }))
}
enum Event { Sweep(Sweep),Done(Result<Summary,String>) }
#[derive(PartialEq,Eq,Clone,Copy)]
enum Shape { Circle,Rectangle,Custom }
#[derive(PartialEq,Eq,Clone,Copy)]
enum Axis { Temperature,Frequency }
struct Panel {
    s:Settings,output:String,shape:Shape,diameter:f64,side_a:f64,side_b:f64,area:f64,
    real:bool,rx:Option<Receiver<Event>>,cancel:Option<Arc<AtomicBool>>,
    data:Vec<Sweep>,freqs:Vec<f64>,total:usize,status:String,error:bool,
    freq_index:usize,sweep_index:usize,follow:bool,axis:Axis,dir:Option<PathBuf>,
}
impl Default for Panel {
    fn default()->Self {
        Self{s:Settings::default(),output:"mediciones".into(),shape:Shape::Circle,diameter:10.,side_a:10.,side_b:10.,area:100.,
        real:false,rx:None,cancel:None,data:vec![],freqs:vec![],total:0,status:"Listo para simular".into(),error:false,
        freq_index:0,sweep_index:0,follow:true,axis:Axis::Temperature,dir:None}
    }
}
impl Drop for Panel {
    fn drop(&mut self){if let Some(flag)=&self.cancel{flag.store(true,Ordering::Relaxed);}}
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
        if self.running()||self.real{return;}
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
        self.freq_index=self.freqs.iter().position(|f|(*f-10000.).abs()<0.01).unwrap_or(0);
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
        ui.heading("Configuración");
        ui.add_enabled_ui(!running,|ui|{
            ui.horizontal(|ui|{ui.selectable_value(&mut self.real,false,"Simulación");ui.selectable_value(&mut self.real,true,"Real");});
            if self.real{ui.colored_label(Color32::LIGHT_YELLOW,"Modo real bloqueado: faltan drivers validados.");}
            ui.separator();ui.strong("Ensayo");
            ui.horizontal(|ui|{ui.selectable_value(&mut self.s.mode,Mode::Thermal,"Ciclo térmico");ui.selectable_value(&mut self.s.mode,Mode::Frequency,"Frecuencia");});
            ui.separator();ui.strong("Temperatura");
            number(ui,if self.s.mode==Mode::Thermal{"Inicial (°C)"}else{"Fija (°C)"},&mut self.s.profile.minimum_c,1.);
            if self.s.mode==Mode::Thermal {
                number(ui,"Máxima (°C)",&mut self.s.profile.maximum_c,1.);
                number(ui,"Paso (°C)",&mut self.s.profile.step_c,0.5);
                number(ui,"Subida (°C/min)",&mut self.s.profile.heating_c_min,0.1);
                number(ui,"Bajada (°C/min)",&mut self.s.profile.cooling_c_min,0.1);
                number(ui,"Meseta (min)",&mut self.s.profile.hold_min,1.);
            }
            ui.separator();ui.strong("LCR / Cp-D");
            number(ui,"Desde (Hz)",&mut self.s.f_min,10.);
            number(ui,"Hasta (Hz)",&mut self.s.f_max,1000.);
            ui.horizontal(|ui|{ui.label("Intervalos/década");ui.add(egui::DragValue::new(&mut self.s.per_decade).range(1..=100));});
            number(ui,"Tensión (V)",&mut self.s.voltage,0.05);
            ui.small("Tensión: metadato del ensayo simulado.");
            ui.separator();ui.strong("Muestra");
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
            ui.separator();ui.strong("Guardado automático");
            ui.label("Carpeta base");ui.text_edit_singleline(&mut self.output);
            ui.horizontal(|ui|{ui.label("Demora por barrido (ms)");ui.add(egui::DragValue::new(&mut self.s.delay_ms).range(0..=5000));});
            ui.small("Carpeta nueva por ensayo; tiempo virtual.");
        });
        ui.separator();
        ui.horizontal(|ui|{
            if ui.add_enabled(!running&&!self.real,egui::Button::new(RichText::new("▶ Iniciar").strong())).clicked(){self.start(ctx);}
            if ui.add_enabled(running,egui::Button::new("■ Detener")).clicked(){self.stop();}
        });
        if !running&&!self.real{
            match self.settings().plan(){Ok(p)=>{ui.small(format!("{} barridos × {} frecuencias = {} registros",p.points.len(),p.frequencies.len(),p.points.len()*p.frequencies.len()));}
            Err(e)=>{ui.colored_label(Color32::LIGHT_RED,e);}}
        }
    }
    fn dashboard(&mut self,ui:&mut egui::Ui){
        let last=self.data.last();
        ui.horizontal_wrapped(|ui|{
            metric(ui,"Temperatura",last.map(|s|format!("{:.2} °C",s.point.temperature_c)));
            metric(ui,"Setpoint virtual",last.map(|s|format!("{:.2} °C",s.setpoint)));
            metric(ui,"Potencia sintética",last.map(|s|format!("{:.0} %",s.power)));
            metric(ui,"Tiempo virtual",last.map(|s|format!("{:.2} min",s.point.elapsed_min)));
            metric(ui,"Etapa",last.map(|s|phase_name(s.point.phase).to_owned()));
        });
        let progress=if self.total==0{0.}else{self.data.len() as f32/self.total as f32};
        ui.add(egui::ProgressBar::new(progress).text(format!("{} / {} barridos",self.data.len(),self.total)));
        if self.error{ui.colored_label(Color32::LIGHT_RED,&self.status);}else{ui.label(&self.status);}
        if let Some(dir)=&self.dir{ui.label(format!("Archivos: {}",dir.display()));}
        ui.separator();
        ui.horizontal_wrapped(|ui|{
            ui.strong("Gráficas");
            ui.selectable_value(&mut self.axis,Axis::Temperature,"vs. temperatura");
            ui.selectable_value(&mut self.axis,Axis::Frequency,"vs. frecuencia");
        });
        if self.axis==Axis::Temperature&&!self.freqs.is_empty(){
            egui::ComboBox::from_id_salt("plot-frequency").selected_text(format!("{:.4} Hz",self.freqs[self.freq_index])).show_ui(ui,|ui|{
                for(i,f)in self.freqs.iter().enumerate(){ui.selectable_value(&mut self.freq_index,i,format!("{f:.4} Hz"));}
            });
        }
        if self.axis==Axis::Frequency&&!self.data.is_empty(){
            ui.checkbox(&mut self.follow,"Último barrido");
            if self.follow{self.sweep_index=self.data.len()-1;}else{ui.add(egui::Slider::new(&mut self.sweep_index,0..=self.data.len()-1).text("Barrido"));}
            let s=&self.data[self.sweep_index];ui.label(format!("{:.2} °C · {}",s.point.temperature_c,phase_name(s.point.phase)));
        }
        self.plot(ui,"epsilon_real","Permitividad ε′",|r|r.epsilon_real);
        self.plot(ui,"loss_tangent","Tangente de pérdidas · tan δ",|r|r.tan_delta);
        self.plot(ui,"epsilon_loss","Permitividad ε″",|r|r.epsilon_loss);
        ui.strong("Perfil térmico virtual");
        let temp:PlotPoints=self.data.iter().map(|s|[s.point.elapsed_min,s.point.temperature_c]).collect();
        Plot::new("thermal_history").height(150.).x_axis_label("Tiempo virtual (min)").y_axis_label("Temperatura (°C)").show(ui,|p|p.line(Line::new(temp).name("Temperatura")));
    }
    fn plot(&self,ui:&mut egui::Ui,id:&str,label:&str,property:impl Fn(&Reading)->f64){
        ui.strong(label);
        let x_label=if self.axis==Axis::Temperature{"Temperatura (°C)"}else{"log10(f / Hz)"};
        Plot::new(id).height(190.).x_axis_label(x_label).legend(Legend::default()).show(ui,|p|{
            if self.axis==Axis::Temperature{
                for(phase,color)in[(Phase::Heating,Color32::LIGHT_RED),(Phase::Hold,Color32::LIGHT_YELLOW),(Phase::Cooling,Color32::LIGHT_BLUE)]{
                    let points:Vec<[f64;2]>=self.data.iter().filter(|s|s.point.phase==phase).filter_map(|s|s.readings.get(self.freq_index).map(|r|[s.point.temperature_c,property(r)])).collect();
                    if !points.is_empty(){p.points(Points::new(points.clone()).name(phase_name(phase)).color(color).radius(2.));
                        if points.len()>1{p.line(Line::new(points).name(phase_name(phase)).color(color));}}
                }
            }else if let Some(s)=self.data.get(self.sweep_index){
                let points:Vec<[f64;2]>=s.readings.iter().map(|r|[r.frequency.log10(),property(r)]).collect();
                p.points(Points::new(points.clone()).name("Simulación").radius(2.));
                if points.len()>1{p.line(Line::new(points).name("Simulación"));}
            }
        });
    }
}
impl eframe::App for Panel {
    fn update(&mut self,ctx:&egui::Context,_frame:&mut eframe::Frame){
        self.poll();if self.running(){ctx.request_repaint_after(Duration::from_millis(33));}
        egui::TopBottomPanel::top("header").show(ctx,|ui|{
            ui.horizontal_wrapped(|ui|{ui.heading("LCR a T");ui.label("HP 4284A · Novus");ui.colored_label(Color32::LIGHT_YELLOW,"SIMULACIÓN OFFLINE — sin conexión a instrumentos");});
        });
        egui::SidePanel::left("configuration").resizable(true).default_width(310.).width_range(270.0..=420.0).show(ctx,|ui|{
            egui::ScrollArea::vertical().show(ui,|ui|self.controls(ui,ctx));
        });
        egui::CentralPanel::default().show(ctx,|ui|{egui::ScrollArea::vertical().show(ui,|ui|self.dashboard(ui));});
    }
}
fn phase_name(phase:Phase)->&'static str{match phase{Phase::Heating=>"Calentamiento",Phase::Hold=>"Meseta / fija",Phase::Cooling=>"Enfriamiento"}}
fn number(ui:&mut egui::Ui,label:&str,value:&mut f64,speed:f64){ui.horizontal(|ui|{ui.label(label);ui.add(egui::DragValue::new(value).speed(speed));});}
fn metric(ui:&mut egui::Ui,label:&str,value:Option<String>){ui.group(|ui|{ui.vertical(|ui|{ui.small(label);ui.label(RichText::new(value.unwrap_or_else(||"—".into())).size(18.).strong());});});}
