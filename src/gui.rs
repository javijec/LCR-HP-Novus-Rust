//! Native GPUI acquisition workspace. Hardware operations run off the UI thread.
use gpui::*;
use gpui_component::{input::{Input,InputState},Root};
use lcr_rust::{acquisition::{self,Mode,Settings},dielectric::Geometry,hardware::{SerialConfig,Parity},real,discovery};
use std::{collections::{BTreeMap,HashMap},path::PathBuf,sync::{Arc,atomic::{AtomicBool,Ordering},mpsc},time::{Duration,Instant}};
actions!(studio, [NextControl, PreviousControl]);
const BG:u32=0x101924;
const PANEL:u32=0x192737;
const BORDER:u32=0x34495d;
const TEXT:u32=0xe6edf5;
const MUTED:u32=0x9db1c6;
const ACCENT:u32=0x116f70;
const CYAN:u32=0x62ded9;
const COLORS:[u32;8]=[0x38bdf8,0xfbbf24,0xc084fc,0x2dd4bf,0xfb7185,0x818cf8,0xa3e635,0xf97316];

#[derive(Clone,Copy,PartialEq)]
enum Shape{Circle,Square,Rectangle,Custom}
#[derive(Clone,Copy,PartialEq)]
enum Page{Acquisition,Instruments,Results}
#[derive(Clone,Copy)]
struct Sample{f:f64,key:f64,t:Option<f64>,epsilon:f64,tan:f64,sweep:usize}
enum Event{Data(Sample),Done(Result<String,String>),Hp(Result<String,String>),Novus(Result<SerialConfig,String>)}
struct Studio{
    fields:HashMap<&'static str,Entity<InputState>>,shape:Shape,mode:Mode,page:Page,real:bool,
    samples:Vec<Sample>,run_mode:Mode,run_real:bool,stop:Option<Arc<AtomicBool>>,
    receiver:Option<mpsc::Receiver<Event>>,status:String,output:String,
    run_started:Option<Instant>,run_elapsed:Duration,run_target:Option<usize>,events:Vec<String>,
    hp_found:Option<String>,novus_found:Option<SerialConfig>,frequency_view:bool,confirm_real:bool,confirm_scan:Option<bool>,_tick:Task<()>,
}
impl Drop for Studio{fn drop(&mut self){if let Some(stop)=&self.stop{stop.store(true,Ordering::Relaxed);}}}
fn column()->Div{div().flex().flex_col().gap_2()}
fn row()->Div{div().flex().items_center().gap_2()}
fn card()->Div{column().p_2().rounded_md().border_1().border_color(rgb(BORDER)).bg(rgb(PANEL))}
fn small(s:impl Into<SharedString>)->Div{div().text_sm().text_color(rgb(MUTED)).child(s.into())}
fn heading(s:impl Into<SharedString>)->Div{div().text_base().font_weight(FontWeight::SEMIBOLD).child(s.into())}
fn metric(label:&str,value:String,color:u32)->Div{card().flex_1().min_w_0().gap_1().child(small(label.to_owned())).child(div().text_xl().font_weight(FontWeight::SEMIBOLD).text_color(rgb(color)).child(value))}
fn section(label:&str)->Div{column().gap_1().flex_1().min_w_0().child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(rgb(CYAN)).child(label.to_owned()))}
fn duration_label(seconds:u64)->String{format!("{:02}:{:02}:{:02}",seconds/3600,(seconds/60)%60,seconds%60)}
impl Studio{
    fn new(window:&mut Window,cx:&mut Context<Self>)->Self{
        let mut fields=HashMap::new();
        let (saved,load_status)=match lcr_rust::connection_config::load(std::path::Path::new("lcr-instruments.conf")){
            Ok(Some(values))=>(values,"Configuración cargada · confirmar instrumentos antes de medir".into()),
            Ok(None)=>(HashMap::new(),"Preparado · simulación offline".into()),
            Err(e)=>(HashMap::new(),format!("Configuración no cargada: {e}. Revisar instrumentos antes de medir"))
        };
        for (key,value) in [("a","10"),("b","8"),("thickness","1"),("fmin","100"),("fmax","1000000"),
            ("density","4"),("tmin","25"),("tmax","150"),("step","2"),("heat","1"),("cool","1"),("hold","10"),
            ("seconds","3"),("name","Muestra_001"),("folder","mediciones"),("voltage","1"),("hp","GPIB0::17::INSTR"),
            ("port","COM3"),("baud","19200"),("parity","even"),("slave","1"),("max_minutes","240"),("max_sweeps","150")]{
            let entity=cx.new(|cx|InputState::new(window,cx).default_value(if matches!(key,"hp"|"port"|"baud"|"parity"|"slave"){saved.get(key).cloned().unwrap_or_else(||value.to_owned())}else{value.to_owned()}));
            cx.observe(&entity,move|s,_,cx|{
                s.confirm_real=false;s.confirm_scan=None;
                if key=="hp"&&!s.hp_verified(cx){s.hp_found=None;}
                if matches!(key,"port"|"baud"|"parity"|"slave")&&!s.novus_verified(cx){s.novus_found=None;}
                cx.notify();
            }).detach();
            fields.insert(key,entity);
        }
        let executor=cx.background_executor().clone();
        let tick=cx.spawn_in(window,async move |this,cx| loop{
            executor.timer(Duration::from_millis(100)).await;
            if this.update_in(cx,|s,window,cx|s.poll(window,cx)).is_err(){break;}
        });
        Self{fields,shape:Shape::Circle,mode:Mode::Thermal,page:Page::Acquisition,real:false,samples:vec![],
            run_mode:Mode::Thermal,run_real:false,stop:None,receiver:None,status:load_status.clone(),
            run_started:None,run_elapsed:Duration::ZERO,run_target:None,events:vec![load_status],output:String::new(),hp_found:None,novus_found:None,frequency_view:false,confirm_real:false,confirm_scan:None,_tick:tick}
    }
    fn value(&self,k:&str,cx:&App)->String{self.fields[k].read(cx).value().to_string()}
    fn number(&self,k:&str,cx:&App)->Result<f64,String>{
        let n:f64=self.value(k,cx).trim().replace(',',".").parse().map_err(|_|format!("Campo {k} inválido"))?;
        if n.is_finite(){Ok(n)}else{Err(format!("Campo {k} no finito"))}
    }
    fn integer(&self,k:&str,cx:&App)->Result<u32,String>{self.value(k,cx).trim().parse().map_err(|_|format!("Campo {k} inválido"))}
    fn settings(&self,cx:&App)->Result<Settings,String>{
        let n=|k|self.number(k,cx);
        let a=n("a")?;
        let geometry=match self.shape{Shape::Circle=>Geometry::Circular{diameter_mm:a},
            Shape::Square=>Geometry::Rectangular{side1_mm:a,side2_mm:a},
            Shape::Rectangle=>Geometry::Rectangular{side1_mm:a,side2_mm:n("b")?},
            Shape::Custom=>Geometry::Other{area_mm2:a}};
        let name=self.value("name",cx);let folder=self.value("folder",cx);
        if name.is_empty()||name=="."||name==".."||!name.chars().all(|c|c.is_alphanumeric()||c=='_'||c=='-')||folder.trim().is_empty(){
            return Err("Nombre: letras, números, guion o guion bajo; carpeta no vacía".into());
        }
        let mut s=Settings::default();
        s.mode=self.mode;s.geometry=geometry;s.thickness=n("thickness")?;
        s.f_min=n("fmin")?;s.f_max=n("fmax")?;s.per_decade=self.integer("density",cx)?;
        s.voltage=n("voltage")?;s.output=PathBuf::from(folder).join(name);
        s.profile.minimum_c=n("tmin")?;
        if self.mode==Mode::Thermal{
            s.profile.maximum_c=n("tmax")?;s.profile.step_c=n("step")?;
            s.profile.heating_c_min=n("heat")?;s.profile.cooling_c_min=n("cool")?;s.profile.hold_min=n("hold")?;
        }
        if !self.real{s.plan()?;}Ok(s)
    }
    fn serial(&self,cx:&App)->Result<SerialConfig,String>{
        let parity=match self.value("parity",cx).trim().to_lowercase().as_str(){"even"|"par"=>Parity::Even,"none"|"ninguna"=>Parity::None,"odd"|"impar"=>Parity::Odd,_=>return Err("Paridad: even, none u odd".into())};
        let slave=self.integer("slave",cx)?;
        if !(1..=247).contains(&slave){return Err("Dirección Modbus: 1–247".into());}
        Ok(SerialConfig{port:self.value("port",cx),baud:self.integer("baud",cx)?,parity,stop_bits:1,slave:slave as u8})
    }
    fn hp_verified(&self,cx:&App)->bool{
        self.hp_found.as_ref().is_some_and(|resource|resource==&self.value("hp",cx))
    }
    fn novus_verified(&self,cx:&App)->bool{
        self.novus_found.as_ref().zip(self.serial(cx).ok()).is_some_and(|(verified,current)|*verified==current)
    }
    fn worker(&mut self,work:impl FnOnce(Arc<AtomicBool>,mpsc::Sender<Event>)+Send+'static)->Result<(),String>{
        let (tx,rx)=mpsc::channel();let stop=Arc::new(AtomicBool::new(false));
        let flag=stop.clone();
        std::thread::Builder::new().name("lcr-worker".into()).spawn(move||work(flag,tx))
            .map_err(|e|format!("No se pudo iniciar el trabajador: {e}"))?;
        self.receiver=Some(rx);self.stop=Some(stop);Ok(())
    }
    fn real_config(&self,mut s:Settings,cx:&App)->Result<real::Config,String>{
        let novus=if self.mode==Mode::Thermal{Some(self.serial(cx)?)}else{None};
        let profile=s.profile;
        s.mode=Mode::Frequency;
        let c=real::Config{settings:s,resource:self.value("hp",cx),novus,
            temperature_step:profile.step_c,minimum_c:profile.minimum_c,maximum_c:profile.maximum_c,
            max_sweeps:if self.mode==Mode::Frequency{1}else{self.integer("max_sweeps",cx)? as usize},
            max_minutes:self.number("max_minutes",cx)?};
        c.validate()?;Ok(c)
    }
    fn start(&mut self,confirmed:bool,cx:&mut Context<Self>){
        if self.stop.is_some(){return;}
        if self.real && (!self.hp_verified(cx)||(self.mode==Mode::Thermal&&!self.novus_verified(cx))){
            self.confirm_real=false;
            self.status="Verificar las conexiones actuales en Instrumentos antes de iniciar una medición real".into();
            return;
        }
        if self.real && !(confirmed && self.confirm_real){
            self.confirm_real=true;
            self.status="Revisar condiciones físicas y confirmar este ensayo real".into();
            return;
        }
        self.confirm_real=false;
        let result=(||->Result<_,String>{
            let s=self.settings(cx)?;
            let config=if self.real{Some(self.real_config(s.clone(),cx)?)}else{None};
            Ok((s,config))
        })();
        let (s,config)=match result{Ok(v)=>v,Err(e)=>{self.status=e;cx.notify();return;}};
        let run_target=if self.real&&self.mode==Mode::Thermal{None}else if let Some(c)=&config{c.validate().ok().map(|f|f.len())}else{s.plan().ok().map(|p|p.points.len()*p.frequencies.len())};
        let started=self.worker(move|stop,tx|{
            let result=if let Some(c)=config{
                real::run(c,&stop,|r|{
                    let _=tx.send(Event::Data(Sample{f:r.frequency_hz,key:r.requested_hz,t:r.before,epsilon:r.epsilon_real,tan:r.tan_delta,sweep:r.sweep}));
                }).map(|r|format!("{} · {} registros · {}",if r.stopped{"Detenido"}else{"Finalizado"},r.rows,r.path.display()))
            }else{
                let mut sweep=0;
                acquisition::run(s,&stop,|r|{
                    sweep+=1;
                    for v in r.readings{
                        let _=tx.send(Event::Data(Sample{f:v.frequency,key:v.frequency,t:Some(r.point.temperature_c),epsilon:v.epsilon_real,tan:v.tan_delta,sweep}));
                    }
                }).map(|r|format!("{} · {} registros · {}",if r.cancelled{"Detenido"}else{"Finalizado"},r.rows,r.directory.display()))
            };
            let _=tx.send(Event::Done(result));
        });
        match started{
            Ok(())=>{
                self.samples.clear();self.output.clear();self.run_mode=self.mode;self.run_real=self.real;self.frequency_view=false;
                self.run_started=Some(Instant::now());self.run_elapsed=Duration::ZERO;self.run_target=run_target;
                self.status=if self.real{"Adquisición REAL experimental; horno externo".into()}else{"Simulación en curso · tiempo virtual".into()};
            },
            Err(e)=>self.status=e,
        }
        cx.notify();
    }
    fn search(&mut self,hp:bool,broad:bool,confirmed:bool,cx:&mut Context<Self>){
        if self.stop.is_some(){return;}
        if broad && !(confirmed && self.confirm_scan==Some(hp)){self.confirm_scan=Some(hp);self.status="Confirmar que el bus está libre y los dispositivos admiten consultas".into();return;}
        self.confirm_scan=None;self.confirm_real=false;
        let config=if hp{None}else{match self.serial(cx){Ok(c)=>Some(c),Err(e)=>{self.status=e;cx.notify();return;}}};
        let resource=self.value("hp",cx);
        self.status="Buscando instrumento; desconectar otros programas del bus".into();
        if hp{self.hp_found=None;}else{self.novus_found=None;}
        if let Err(e)=self.worker(move|stop,tx|{
            let event=if hp{Event::Hp(if broad{discovery::hp(&stop)}else{lcr_rust::hardware::hp_identify(&resource).map(|_|resource)})}else{
                let c=config.unwrap();
                Event::Novus(if broad{discovery::novus(&stop,c)}else{lcr_rust::hardware::N1200Monitor::open(&c).and_then(|mut m|m.sample()).map(|_|c)})
            };
            let _=tx.send(event);
        }){self.status=e;}cx.notify();
    }
    fn poll(&mut self,window:&mut Window,cx:&mut Context<Self>){
        // A bounded batch keeps the UI responsive even for fast simulations.
        let mut events=Vec::new();let mut disconnected=false;
        if let Some(rx)=&self.receiver{
            for _ in 0..4096{match rx.try_recv(){Ok(e)=>events.push(e),Err(mpsc::TryRecvError::Empty)=>break,
                Err(mpsc::TryRecvError::Disconnected)=>{disconnected=true;break;}}}
        }
        if events.is_empty()&&!disconnected{if let Some(t)=self.run_started{let elapsed=t.elapsed();if elapsed.as_secs()!=self.run_elapsed.as_secs(){self.run_elapsed=elapsed;cx.notify();}}return;}
        for e in events{match e{
            Event::Data(s)=>self.samples.push(s),
            Event::Done(r)=>{if let Some(t)=self.run_started.take(){self.run_elapsed=t.elapsed();}self.status=match r{Ok(s)=>{self.output=s.clone();s},Err(e)=>e};self.receiver=None;self.stop=None;},
            Event::Hp(r)=>{let r=if self.stop.as_ref().is_some_and(|s|s.load(Ordering::Relaxed)){Err("Búsqueda cancelada".into())}else{r};self.status=match r{Ok(s)=>{self.fields["hp"].update(cx,|state,cx|state.set_value(s.clone(),window,cx));self.hp_found=Some(s.clone());format!("HP identificado y configurado: {s}")},Err(e)=>e};self.receiver=None;self.stop=None;},
            Event::Novus(r)=>{let r=if self.stop.as_ref().is_some_and(|s|s.load(Ordering::Relaxed)){Err("Búsqueda cancelada".into())}else{r};self.status=match r{Ok(c)=>{let parity=match c.parity{Parity::Even=>"even",Parity::None=>"none",Parity::Odd=>"odd"};for (k,v) in [("port",c.port.clone()),("baud",c.baud.to_string()),("parity",parity.to_owned()),("slave",c.slave.to_string())]{self.fields[k].update(cx,|state,cx|state.set_value(v,window,cx));}self.novus_found=Some(c.clone());format!("N1200 identificado y configurado: {} / {} / {:?} / ID {}",c.port,c.baud,c.parity,c.slave)},Err(e)=>e};self.receiver=None;self.stop=None;}
        }}
        if disconnected&&self.receiver.is_some(){if let Some(t)=self.run_started.take(){self.run_elapsed=t.elapsed();}self.status="El trabajador terminó sin resultado".into();self.stop=None;self.receiver=None;}
        self.record_status();cx.notify();
    }
    fn record_status(&mut self){
        if self.events.last()!=Some(&self.status){self.events.push(self.status.clone());if self.events.len()>100{self.events.remove(0);}}
    }
    fn field(&self,key:&str,label:&str)->Div{
        column().gap_1().min_w_0().flex_1().child(small(label.to_owned())).child(Input::new(&self.fields[key]))
    }
    fn button(&self,id:&'static str,label:&str,active:bool,cx:&mut Context<Self>,action:impl Fn(&mut Self,&mut Context<Self>)+'static)->Stateful<Div>{
        div().id(id).tab_index(0).focus(|style|style.border_color(rgb(CYAN))).px_2().py_1().rounded_md().border_1().border_color(rgb(if active{CYAN}else{BORDER}))
            .bg(rgb(if active{ACCENT}else{0x223447})).text_sm().hover(|style|style.bg(rgb(0x345267)))
            .cursor_pointer().child(label.to_owned()).on_click(cx.listener(move|s,_,_,cx|{action(s,cx);s.record_status();cx.notify();}))
    }
    fn acquisition(&self,cx:&mut Context<Self>)->Div{
        let busy=self.stop.is_some();
        let mut geometry=row().gap_1().flex_wrap();
        for (id,label,shape) in [("circle","○ Circular",Shape::Circle),("square","□ Cuadrada",Shape::Square),("rect","▭ Rectangular",Shape::Rectangle),("custom","Área libre",Shape::Custom)]{
            geometry=geometry.child(self.button(id,label,self.shape==shape,cx,move|s,_|if s.stop.is_none(){s.shape=shape;s.confirm_real=false;}));
        }
        let dim_label=match self.shape{Shape::Circle=>"Diámetro · mm",Shape::Square=>"Lado · mm",Shape::Rectangle=>"Largo · mm",Shape::Custom=>"Área · mm²"};
        let mut dims=row().child(self.field("a",dim_label));
        if self.shape==Shape::Rectangle{dims=dims.child(self.field("b","Ancho · mm"));}
        dims=dims.child(self.field("thickness","Espesor · mm"));
        let mode=section("Modo de medición").child(row().gap_1().flex_wrap()
            .child(self.button("freq","Solo HP",self.mode==Mode::Frequency,cx,|s,_|if s.stop.is_none(){s.mode=Mode::Frequency;s.confirm_real=false;}))
            .child(self.button("thermal","HP + Novus",self.mode==Mode::Thermal,cx,|s,_|if s.stop.is_none(){s.mode=Mode::Thermal;s.confirm_real=false;})))
            .child(row().gap_1().flex_wrap().child(self.button("simulation","Simulación",!self.real,cx,|s,_|if s.stop.is_none(){s.real=false;s.confirm_real=false;}))
            .child(self.button("real","Real",self.real,cx,|s,_|if s.stop.is_none(){s.real=true;s.confirm_real=false;})));
        let spectral=section("Barrido de frecuencia").child(row().child(self.field("fmin","Inicial · Hz")).child(self.field("fmax","Final · Hz")))
            .child(row().child(self.field("density","Intervalos/década")).child(self.field("seconds","s/punto estimados")).child(self.field("voltage","Límite V")));
        let mut config=card().gap_2().child(row().child(heading("Configuración del ensayo")).child(div().flex_1())
            .child(small(if busy{"Operación activa · ajustes para el próximo ensayo"}else{"Preparación"})))
            .child(row().items_start().child(mode).child(section("Geometría de la muestra").flex_grow().child(geometry).child(dims)).child(spectral));
        let mut thermal=section(if self.mode==Mode::Thermal{"Programa térmico · referencia"}else{"Temperatura de referencia"})
            .child(row().child(self.field("tmin","Inicial · °C")).when(self.mode==Mode::Thermal,|r|r.child(self.field("tmax","Final · °C")).child(self.field("step","Paso · °C"))));
        if self.mode==Mode::Thermal{
            thermal=thermal.child(row().child(self.field("heat","Calent. · °C/min")).child(self.field("cool","Enfriam. · °C/min")).child(self.field("hold","Meseta · min")));
        }
        let mut saving=section("Guardado automático · CSV").child(row().child(self.field("name","Nombre de muestra")).child(self.field("folder","Carpeta de destino")));
        if self.real{saving=saving.child(row().child(self.field("max_minutes","Límite · min")).when(self.mode==Mode::Thermal,|r|r.child(self.field("max_sweeps","Máximo barridos"))));}
        config=config.child(div().h(px(1.)).bg(rgb(BORDER))).child(row().items_start().child(thermal).child(saving));
        if self.real&&self.mode==Mode::Thermal{config=config.child(small("Horno externo: configurar las rampas localmente. La aplicación no escribe al Novus."));}
        let estimate=if self.real{match self.settings(cx).and_then(|s|self.real_config(s,cx)){Ok(c)=>c.validate().map(|f|(f.len(),c.max_sweeps,true)),Err(e)=>Err(e)}}else{self.settings(cx).and_then(|s|s.plan()).map(|p|(p.frequencies.len(),p.points.len(),false))};
        let estimate_panel=match estimate{
            Ok((n,sweeps,real_limit))=>{
                let seconds=self.number("seconds",cx).ok().filter(|s|*s>0.);
                card().gap_1().child(heading("Estimación del ensayo"))
                    .child(row().child(metric("Puntos/barrido",n.to_string(),CYAN)).child(metric(if real_limit{"Máx. barridos"}else{"Barridos"},sweeps.to_string(),TEXT)))
                    .child(small(format!("{} registros {}",n*sweeps,if real_limit{"como máximo"}else{"planificados"})))
                    .child(small(seconds.map(|s|format!("{:.1} min/barrido · sin esperas térmicas",n as f64*s/60.)).unwrap_or("Indicar segundos/punto válidos".into())))
            },
            Err(e)=>card().child(heading("Revisar configuración")).child(div().text_sm().text_color(rgb(0xfbbf24)).child(e))
        };
        let plot_mode=if self.samples.is_empty()&&self.run_started.is_none(){self.mode}else{self.run_mode};
        let thermal_view=plot_mode==Mode::Thermal&&!self.frequency_view;
        let last=self.samples.last();
        let mut progress=card().flex_1().min_w_0().gap_1().child(small("Adquisición"))
            .child(heading(match self.run_target{Some(n) if self.run_started.is_some()||!self.samples.is_empty()=>format!("{} / {n} puntos",self.samples.len()),_=>format!("{} puntos",self.samples.len())}));
        if let Some(n)=self.run_target.filter(|n|*n>0){
            let percent=(100.*self.samples.len() as f32/n as f32).min(100.);
            progress=progress.child(div().h(px(5.)).w_full().rounded_md().bg(rgb(BORDER)).child(div().h_full().w(relative(percent/100.)).rounded_md().bg(rgb(CYAN))));
        }
        let telemetry=row().child(metric("Temperatura",last.and_then(|s|s.t).map(|t|format!("{t:.2} °C")).unwrap_or("— °C".into()),CYAN))
            .child(metric("Frecuencia",last.map(|s|format!("{:.4} Hz",s.f)).unwrap_or("— Hz".into()),0x7ec8f8))
            .child(metric("Permitividad ε′",last.map(|s|format!("{:.5e}",s.epsilon)).unwrap_or("—".into()),CYAN))
            .child(metric("Pérdidas tan δ",last.map(|s|format!("{:.5e}",s.tan)).unwrap_or("—".into()),0xcda4ef)).child(progress);
        let mut plots=column().flex_1().min_w_0()
            .child(row().child(heading(if self.samples.is_empty(){"Gráficos en vivo"}else if self.run_real{"Datos REALES experimentales"}else{"Datos SIMULADOS"})).child(div().flex_1()).child(small(format!("Barrido {}",last.map(|s|s.sweep).unwrap_or(0)))))
            .child(chart("Permitividad relativa ε′",&self.samples,thermal_view,false).h(px(220.)).flex_shrink_0())
            .child(chart("Tangente de pérdidas tan δ",&self.samples,thermal_view,true).h(px(220.)).flex_shrink_0());
        if thermal_view{plots=plots.child(small("Series por frecuencia solicitada · PV previa en datos reales · colores repetidos cada 8 series"));}
        let mut controls=column().w(px(300.)).flex_shrink_0()
            .child(card().child(heading("Instrumentos"))
                .child(row().child(div().text_color(rgb(if self.hp_verified(cx){0x52d6a1}else{MUTED})).child("●")).child(small("HP 4284A")).child(div().flex_1()).child(small(if self.hp_verified(cx){"Verificado"}else{"Sin verificar"})))
                .child(row().child(div().text_color(rgb(if self.novus_verified(cx){0x52d6a1}else{MUTED})).child("●")).child(small("Novus N1200")).child(div().flex_1()).child(small(if self.mode==Mode::Frequency{"No requerido"}else if self.novus_verified(cx){"Verificado"}else{"Sin verificar"})))
                .child(self.button("inst-shortcut","Configurar instrumentos",false,cx,|s,_|{s.page=Page::Instruments;s.confirm_real=false;s.confirm_scan=None;})))
            .child(estimate_panel)
            .child(card().child(heading("Vista de los gráficos"))
                .child(row().gap_1().flex_wrap().when(plot_mode==Mode::Thermal,|r|r.child(self.button("view-t","Temperatura",thermal_view,cx,|s,_|s.frequency_view=false)))
                    .child(self.button("view-f","Frecuencia",!thermal_view,cx,|s,_|s.frequency_view=true))))
            .child(card().child(heading("Control del ensayo")).child(small(format!("Tiempo real · {}",duration_label(self.run_elapsed.as_secs()))))
                .child(self.button("start",if busy{"Operación activa"}else{"▶ Iniciar ensayo"},!busy,cx,|s,cx|s.start(false,cx)).w_full())
                .child(self.button("stop","■ Detener operación",false,cx,|s,_|if let Some(stop)=&s.stop{stop.store(true,Ordering::Relaxed);s.status="Cancelación solicitada; no detiene el horno".into();}).w_full()));
        if self.real&&self.confirm_real&&!busy{
            controls=controls.child(card().child(heading("Confirmación de seguridad"))
                .child(small(format!("HP: {} · Novus: {}",self.value("hp",cx),if self.mode==Mode::Thermal{self.serial(cx).map(|c|format!("{} · {} baud · {:?} · 8/{} · ID {}",c.port,c.baud,c.parity,c.stop_bits,c.slave)).unwrap_or("configuración inválida".into())}else{"no utilizado".into()})))
                .child(small("Verifiqué la conexión de la muestra, Cp-D/BUS/ASCII, excitación y bias DC seguros, sensor y unidad correctos, protección independiente del horno si se utiliza, y buses libres. Detener adquisición NO detiene el horno."))
                .child(self.button("confirm-real","Confirmo condiciones e inicio REAL",true,cx,|s,cx|s.start(true,cx)))
                .child(self.button("cancel-real","Cancelar confirmación",false,cx,|s,_|s.confirm_real=false)));
        }
        let log=card().gap_1().child(heading("Registro de eventos")).child(column().id("event-log").h(px(76.)).overflow_y_scroll()
            .children(self.events.iter().rev().take(100).map(|e|small(format!("• {e}")))));
        div().flex_1().min_h_0().child(column().id("dashboard-scroll").size_full().overflow_y_scroll().p_2().child(config).child(telemetry)
            .child(row().items_start().child(plots).child(controls)).child(log))
    }
    fn save_instruments(&mut self,cx:&mut Context<Self>){
        if self.stop.is_some(){return;}
        if let Err(e)=self.serial(cx){self.status=e;return;}
        let mut text=String::new();
        for k in ["hp","port","baud","parity","slave"]{
            let value=self.value(k,cx);
            if value.contains('\n')||value.contains('\r'){self.status="Configuración inválida".into();return;}
            text.push_str(&format!("{k}={value}\n"));
        }
        self.status=match lcr_rust::connection_config::save(std::path::Path::new("lcr-instruments.conf"),&text){Ok(())=>"Configuración guardada para la próxima sesión".into(),Err(e)=>format!("Error guardando instrumentos: {e}")};
    }
    fn instruments(&self,cx:&mut Context<Self>)->Div{
        column().flex_1().p_4().child(heading("Configuración de instrumentos"))
            .child(small("Cerrar LabVIEW y NI MAX antes de buscar. No explorar buses en uso. Verificar las conexiones en cada sesión y después de editar parámetros."))
            .child(card().child(heading("HP 4284A · NI-VISA / GPIB"))
                .child(self.field("hp","Recurso VISA")).child(self.button("test-hp","Probar recurso seleccionado",false,cx,|s,cx|s.search(true,false,false,cx))).child(self.button("search-hp","Buscar HP automáticamente",false,cx,|s,cx|s.search(true,true,false,cx)))
                .child(small(if self.hp_verified(cx){"Conexión actual verificada en esta sesión"}else{"Sin identificación verificada"})))
            .child(card().child(heading("Novus N1200 · Modbus RTU"))
                .child(self.field("port","Puerto serie")).child(row().child(self.field("baud","Baudios").flex_1()).child(self.field("slave","Dirección").flex_1()))
                .child(self.field("parity","Paridad: even / none / odd")).child(small("8 bits · 1 stop · solo FC03"))
                .child(self.button("test-novus","Probar puerto y dirección seleccionados",false,cx,|s,cx|s.search(false,false,false,cx))).child(self.button("search-novus","Buscar Novus automáticamente",false,cx,|s,cx|s.search(false,true,false,cx)))
                .child(small(if self.novus_verified(cx){"Conexión actual verificada en esta sesión"}else{"Sin identificación verificada"})))
            .child(if let Some(hp)=self.confirm_scan{card().child(small("La búsqueda amplia consulta múltiples dispositivos. Confirmá que el bus está libre y que los equipos toleran estas consultas.")).child(self.button("confirm-search","Confirmar búsqueda amplia",true,cx,move|s,cx|s.search(hp,true,true,cx))).child(self.button("cancel-confirm-search","Cancelar",false,cx,|s,_|s.confirm_scan=None))}else{div()})
            .child(self.button("save-instruments","Guardar configuración",true,cx,|s,cx|s.save_instruments(cx)))
            .child(self.button("cancel-search","Cancelar operación",false,cx,|s,_|if let Some(stop)=&s.stop{stop.store(true,Ordering::Relaxed);}))
            .child(small("VISA real solo en Windows. No se configura ni se arranca el horno."))
    }
}
impl Render for Studio{
    fn render(&mut self,window:&mut Window,cx:&mut Context<Self>)->impl IntoElement{
        let page=match self.page{
            Page::Acquisition=>self.acquisition(cx),
            Page::Instruments=>self.instruments(cx),
            Page::Results=>column().flex_1().p_4().child(heading("Último ensayo")).child(self.output.clone())
                .child(small("CSV original y convertido, configuración y estado en la carpeta de ensayo."))
                .child(chart("Permitividad relativa ε′",&self.samples,self.run_mode==Mode::Thermal,false))
                .child(chart("Tangente de pérdidas tan δ",&self.samples,self.run_mode==Mode::Thermal,true)),
        };
        column().id("studio-root").on_action(cx.listener(|_,_:&NextControl,window,_|window.focus_next()))
            .on_action(cx.listener(|_,_:&PreviousControl,window,_|window.focus_prev()))
            .size_full().bg(rgb(BG)).text_color(rgb(TEXT)).gap_0()
            .when(cfg!(windows),|root|root.child(windows_titlebar(window)))
            .child(row().px_3().py_2().bg(rgb(PANEL)).border_b_1().border_color(rgb(BORDER))
                .child(div().text_xl().text_color(rgb(CYAN)).child("∿")).child(column().gap_0().child(heading("LCR Studio")).child(small("Medición de propiedades dieléctricas"))).child(div().flex_1())
                .child(self.button("nav-acq","Adquisición",self.page==Page::Acquisition,cx,|s,_|{s.page=Page::Acquisition;s.confirm_real=false;s.confirm_scan=None;}))
                .child(self.button("nav-inst","Instrumentos",self.page==Page::Instruments,cx,|s,_|{s.page=Page::Instruments;s.confirm_real=false;s.confirm_scan=None;}))
                .child(self.button("nav-results","Resultados",self.page==Page::Results,cx,|s,_|{s.page=Page::Results;s.confirm_real=false;s.confirm_scan=None;})))
            .child(page).child(row().p_2().bg(rgb(PANEL)).border_t_1().border_color(rgb(BORDER)).child(div().flex_1().text_sm().child(self.status.clone()))
                .child(small(if self.real{"REAL experimental"}else{"SIMULACIÓN"})))
    }
}
fn windows_titlebar(window:&Window)->Div{
    let ctrl=|id:&'static str,glyph:&'static str,area:WindowControlArea,close:bool|{
        div().id(id).w(px(42.)).h_full().flex().justify_center().items_center()
            .window_control_area(area).hover(move|s|s.bg(rgb(if close{0xb52c37}else{0x34495d}))).child(glyph)
    };
    div().flex().items_center().h(px(32.)).flex_shrink_0().bg(rgb(0x162332)).border_b_1().border_color(rgb(BORDER))
        .child(div().id("titlebar-drag").flex_1().h_full().flex().items_center().px_3().window_control_area(WindowControlArea::Drag).child("LCR Studio"))
        .child(ctrl("window-min","—",WindowControlArea::Min,false))
        .child(ctrl("window-max",if window.is_maximized(){"❐"}else{"□"},WindowControlArea::Max,false))
        .child(ctrl("window-close","×",WindowControlArea::Close,true))
}
fn chart(title:&str,data:&[Sample],thermal:bool,loss:bool)->Div{
    let latest=data.last().map(|s|s.sweep).unwrap_or(0);
    let mut series:BTreeMap<u64,Vec<(f64,f64)>>=BTreeMap::new();
    for s in data{
        let x=if thermal{match s.t{Some(t)=>t,None=>continue}}else{if s.sweep!=latest{continue;}s.f.log10()};
        let y=if loss{s.tan}else{s.epsilon};
        if x.is_finite()&&y.is_finite(){series.entry(if thermal{s.key.to_bits()}else{0}).or_default().push((x,y));}
    }
    let mut limits=(f64::INFINITY,f64::NEG_INFINITY,f64::INFINITY,f64::NEG_INFINITY);
    for points in series.values(){for &(x,y) in points{limits.0=limits.0.min(x);limits.1=limits.1.max(x);limits.2=limits.2.min(y);limits.3=limits.3.max(y);}}
    let valid=limits.0.is_finite();
    let (xmin,xmax,ymin,ymax)=if valid{
        let (a,b,c,d)=limits;
        let dx=if a==b{if thermal{1.}else{0.25}}else{0.};
        let dy=if c==d{(c.abs()*0.05).max(1e-8)}else{(d-c)*0.06};
        (a-dx,b+dx,c-dy,d+dy)
    }else if thermal{(25.,150.,0.,1.)}else{(2.,6.,0.,1.)};
    let labels=if valid{format!("X: {:.3} – {:.3} {}     Y: {:.4e} – {:.4e}",xmin,xmax,if thermal{"°C"}else{"log₁₀(Hz)"},ymin,ymax)}else{"Sin datos · iniciar ensayo".into()};
    let legend=if thermal&&valid{series.keys().take(8).enumerate().map(|(i,k)|(COLORS[i],format!("{:.4} Hz",f64::from_bits(*k)))).collect::<Vec<_>>()}else{Vec::new()};
    let graph=canvas(|_,_,_|(),move|bounds,_,window,_|{
        let left=bounds.origin.x+px(10.);let top=bounds.origin.y+px(8.);
        let w=if bounds.size.width>px(21.){bounds.size.width-px(20.)}else{px(1.)};let h=if bounds.size.height>px(17.){bounds.size.height-px(16.)}else{px(1.)};
        for i in 0..=4{
            let y=top+h*(i as f32/4.);
            let mut path=PathBuilder::stroke(px(1.));path.move_to(point(left,y));path.line_to(point(left+w,y));
            if let Ok(p)=path.build(){window.paint_path(p,rgb(0x364354));}
        }
        for i in 0..=5{
            let x=left+w*(i as f32/5.);
            let mut path=PathBuilder::stroke(px(1.));path.move_to(point(x,top));path.line_to(point(x,top+h));
            if let Ok(p)=path.build(){window.paint_path(p,rgb(0x2c4052));}
        }
        for (index,points) in series.values().enumerate(){
            let mut path=PathBuilder::stroke(px(1.6));
            let mut last=None;
            for (i,&(x,y)) in points.iter().enumerate(){
                let p=point(left+w*((x-xmin)/(xmax-xmin).max(1e-12)) as f32,top+h*(1.-((y-ymin)/(ymax-ymin).max(1e-12)) as f32));
                if i==0{path.move_to(p);}else{path.line_to(p);}last=Some(p);
            }
            if points.len()==1{if let Some(p)=last{path.line_to(point(p.x+px(2.),p.y));}}
            if let Ok(p)=path.build(){window.paint_path(p,rgb(COLORS[index%COLORS.len()]));}
        }
    }).w_full().flex_1().min_h(px(60.));
    let mut ticks=row().justify_between();
    for i in 0..=5{
        let x=xmin+(xmax-xmin)*i as f64/5.;
        ticks=ticks.child(small(if thermal{format!("{x:.1}")}else{format!("{:.2e}",10_f64.powf(x))}));
    }
    let ylabels=column().h_full().justify_between().flex_shrink_0().w(px(70.)).children((0..=4).map(|i|small(format!("{:.2e}",ymax-(ymax-ymin)*i as f64/4.))));
    let mut panel=card().flex_1().min_h(px(150.)).gap_1().child(row().child(heading(title.to_owned())).child(div().flex_1()).child(small(if valid{"Datos adquiridos"}else{"Sin datos"})))
        .child(row().flex_1().min_h_0().items_start().child(ylabels).child(column().flex_1().min_w_0().min_h_0().child(graph).child(ticks)))
        .child(small(if thermal{"Temperatura (°C)"}else{"Frecuencia (Hz) · escala logarítmica"}));
    if !legend.is_empty(){panel=panel.child(row().flex_wrap().gap_1().children(legend.into_iter().map(|(c,s)|div().text_sm().text_color(rgb(c)).child(format!("━ {s}")))));}
    if !valid{panel=panel.child(small("Esperando inicio del ensayo"));}
    else{panel=panel.child(small(labels));}
    panel
}
pub fn launch()->Result<(),String>{
    let launch_error=Arc::new(std::sync::Mutex::new(None::<String>));
    let error=launch_error.clone();
    Application::new().run(move|cx|{
        gpui_component::init(cx);
        cx.bind_keys([KeyBinding::new("tab",NextControl,None),KeyBinding::new("shift-tab",PreviousControl,None)]);
        let bounds=Bounds::centered(None,size(px(1280.),px(850.)),cx);
        let titlebar=TitlebarOptions{title:Some("LCR Studio".into()),appears_transparent:cfg!(windows),..Default::default()};
        match cx.open_window(WindowOptions{titlebar:Some(titlebar),window_bounds:Some(WindowBounds::Windowed(bounds)),window_min_size:Some(size(px(1080.),px(650.))),is_movable:true,is_resizable:true,is_minimizable:true,..Default::default()},|window,cx|{
            window.set_window_title("LCR Studio");
            let view=cx.new(|cx|Studio::new(window,cx));
            cx.new(|cx|Root::new(view,window,cx))
        }){Ok(_)=>cx.activate(true),Err(e)=>{*error.lock().unwrap()=Some(format!("No se pudo abrir GPUI: {e}"));cx.quit();}}
    });
    let result=launch_error.lock().unwrap().take();
    result.map_or(Ok(()),Err)
}
