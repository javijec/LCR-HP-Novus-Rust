# LCR Studio — migración GPUI (1.0.0-rc.2)

Rama de desarrollo. Sustituye eframe/egui por GPUI 0.2.2 + gpui-component 0.4.2. Conserva CLI, motores científicos y adquisición experimental. Ejecutar `cargo run --release` o `cargo test --no-default-features`. Compilación y uso físico pendientes de validación. No controla el horno: detener adquisición no detiene calefacción.

La nueva vista incluye dos modos, cuatro geometrías, perfil térmico simple, intervalos por década, estimación, carpeta de muestra, gráficas en vivo y pantalla de instrumentos. Detección HP por enumeración VISA GPIB y consulta ID; Novus por lectura FC03 con combinaciones frecuentes y dirección configurable. Las detecciones completan automáticamente los campos; Guardar configuración persiste los parámetros en lcr-instruments.conf (directorio de ejecución). El editor multisegmento e historial completo siguen pendientes. Cerrar otros programas antes de detectar. La búsqueda amplia requiere confirmación y también se puede probar solo el recurso seleccionado. Cada adquisición real requiere una confirmación de seguridad independiente y verificar las conexiones seleccionadas en cada sesión, incluso tras cargar una configuración guardada. Editar los parámetros invalida la verificación. El archivo de conexiones se valida íntegramente y reemplaza de forma atómica; errores de lectura se muestran al operador. No operar sin supervisión.

## Dashboard de adquisición

Configuración compacta superior, indicadores de temperatura/frecuencia/permitividad/pérdidas, gráficos con ejes y leyenda, panel de estimación e instrumentos, acciones y registro de estados. En Windows se dibuja una barra propia con zonas de control de ventana GPUI (minimizar, maximizar/restaurar, cerrar y arrastrar); en otros sistemas se conserva la configuración de título del sistema. Los estados de conexión indican verificación, no conexión persistente. El tiempo mostrado es tiempo de ejecución, no tiempo térmico simulado. No se ofrece pausa ni mapa T-f hasta implementar sus semánticas y validarlos. La apariencia, controles y escalado DPI requieren prueba local.

## Documentación histórica de rc.1 (interfaz anterior)

# LCR Studio — 1.0.0-rc.1
Prototipo offline; no es aún un reemplazo del sistema de laboratorio. GUI nativa con eframe/egui; núcleo offline sin dependencias externas.
La versión candidata incorpora adquisición real experimental separada del modo simulado; el control del horno continúa local.

## Release candidate 1.0
- Programas: editor de hasta 9 segmentos, importación del perfil térmico, preview, recetas locales, lectura directa FC03 de programas 1–20 y respaldo crudo.
- Ensayo real: barrido HP por frecuencia (Windows VISA), sin modificar tensión ni bias, lectura de frecuencia real; opcional Novus N1200 identificado por ID 48 con temperatura antes/después de cada medición. Se dispara un nuevo barrido cuando el cambio absoluto de PV respecto del inicio anterior alcanza el paso configurado. Límite de tiempo y registros; se detiene ante fallo de lectura, PV fuera de límites o cancelación. El timeout/cancelación se comprueba entre operaciones y no es un interlock.
- Resultados reales: CSV por ensayo, etiquetas REAL, temperatura antes/después, SP crudo, MV, programa/segmento, Cp, tan delta, epsilon. Gráfica real separada de simulación. El explorador histórico sigue limitado a archivos simulados; CSV reales pueden analizarse externamente.
- No se habilita escritura de parámetros térmicos, arranque o parada del horno. Requiere verificar modelo/firmware, escala SP, límites de muestra/horno, respaldo y protección independiente antes de implementar esas acciones. El botón Detener adquisición NO detiene el horno.
- HP necesita preparación local Cp-D, BUS, ASCII y niveles seguros. No se ha probado en hardware. Debe contrastarse con LabVIEW antes de una versión 1.0 estable.
- Validación: ejecutar cargo test, confirmar CI Windows/Linux, probar ID y registro 8, comparar PV con display, ensayar barrido de referencia a temperatura ambiente, comparar con LabVIEW y luego hacer ensayo térmico supervisado. No usar para operación sin supervisión.
- Manuales: https://device.report/manual/15350245 ; https://manualzz.com/doc/28226674/hewlett-packard-4284a-precision-lcr-meter-operation-manual

 La pestaña Instrumentos ofrece diagnóstico real; no escribe registros del horno.

## Monitor N1200 v0.6
- Modelo objetivo N1200 estándar, ID de registro 8 = 48. Rechaza cualquier otro ID. Firmware en 7.
- Monitor de solo lectura, FC03, conexión persistente mientras esté activo, actualización aproximadamente cada segundo más latencia de consultas; se detiene ante error. Impide iniciar otros diagnósticos o ensayos desde la aplicación mientras monitorea.
- Confirmar físicamente entrada de temperatura antes de activar. PV signed i16 / 10; unidad reg. 67; MV / 10 (% de salida). SP crudo y candidato según DPPO, pendiente contrastar con display. No usar como control de seguridad.
- Lee estado 6/9/10, programa/segmento 72/70 y detecta bits de error de PV 0–5 del registro 10. Gráfica PV, últimas 3600 muestras en memoria; no exportación de monitor en esta versión. No hay escrituras ni programación térmica real.
- Referencia: manual N1200, anexo protocolo 16.4 (https://manuals.plus/novus/n1200-universal-controller-manual). Validar firmware y hardware.
## Comunicación v0.5
- Windows: instalar NI-VISA y el driver del adaptador GPIB (NI-488.2 si corresponde). No requiere enlazar VISA al compilar: carga dinámica de la DLL del sistema al abrir la sesión. Confirmar arquitectura de Rust/NI-VISA.
- HP: identificar con *IDN?; prueba puntual requiere Cp-D, trigger BUS, formato ASCII y excitación ya configurada por el operador. No cambia frecuencia, tensión o bias. Lee frecuencia y tensión, ejecuta ABOR/INIT, TRIG:IMM y FETCH?, verifica SYST:ERR? y status de medición. No inicia adquisición automática.
- Novus: RTU 8 bits, baud/paridad/stop/slave configurables, FC03 registro individual. Candidatos PDU 0,1,2,30 recuperados del análisis previo; respuesta cruda con CRC, dirección, longitud y excepciones verificados. Sin escrituras, ni interpretación como PV/SP/potencia hasta confirmar modelo.
- Diagnóstico en hilo separado con timeout de VISA 5 s por lectura y serie 1.5 s por operación; sin sesiones persistentes. Cerrar LabVIEW y paneles de NI MAX antes de probar. No correr diagnósticos sobre una medición activa de otro software.
- Linux: diagnóstico Modbus disponible; VISA todavía solo Windows. No se ha probado físicamente.
- Referencias: https://www.ni.com/docs/en-US/bundle/ni-visa-api-ref/page/ni-visa-api-ref/viopen.html ; https://manualzz.com/doc/28226674/hewlett-packard-4284a-precision-lcr-meter-operation-manual ; https://www.modbus.org/file/secure/modbusprotocolspecification.pdf


## Interfaz gráfica (v0.4)
- Cuatro pestañas, tema claro/oscuro, panel compacto de adquisición y tarjetas de indicadores.
- Gráficas multifrecuencia (hasta 12), filtros de calentamiento/meseta/enfriamiento, escalas lineales y log10, leyenda, zoom y cursor.
- Perfiles locales .profile: guardado y carga de parámetros sin sobrescribir archivos existentes.
- Resultados: abrir pares CSV de simulaciones v0.2+; buscar carpetas bajo una raíz configurable; tabla de barrido.
- Exportación de CSV original/convertido, SVG vectorial de las series seleccionadas y LVM experimental (no verificado contra LabVIEW).
- Los parámetros de instrumentos son referencias de sesión; diagnóstico físico bajo demanda, sin persistencia de ajustes.
- La estética y el funcionamiento gráfico requieren prueba local; CI compila y prueba el núcleo.

### Ejecutar
```powershell
cargo run --release
```
También funciona con `cargo run -- gui`. El primer build descarga eframe/egui.
- Ciclo térmico o barrido a temperatura fija, geometrías, tensión como metadato e intervalos por década.
- Adquisición sintética en hilo separado, inicio/parada, avance y gráficas de ε′, tan δ y ε″ vs temperatura o log10(f/Hz). Selector de frecuencia y barrido; perfil térmico virtual.
- Potencia y setpoint sintéticos. El pico dieléctrico es ilustrativo, no experimental ni una reproducción validada de LabVIEW.
- Guardado automático por ensayo en `mediciones/sim-<timestamp>-<suffix>/`: original.csv, convertido.csv, configuracion.txt, estado.txt. No sobrescribe. Detener conserva barridos completos; esperar el estado Detenido antes de cerrar. Interrupción abrupta o fallo de disco puede dejar archivos parciales. Cada fila marcada SIMULATION.
- Modo real bloqueado: no abre VISA, puertos serie ni escribe al horno. Tensión no modifica el modelo.
- CLI histórica conservada; GUI usa CSV ampliado con setpoint, potencia y tensión.
- Linux: instalar libgl1-mesa-dev, libxkbcommon-dev, libwayland-dev y dependencias X11 si faltan.
- CI compila GUI y ejecuta pruebas del motor, no comprueba la apertura gráfica ni instrumentos.
- Pruebas sin compilar GUI: `cargo test --no-default-features`.

## Ejecutar CLI (Windows, PowerShell, con Rust instalado)
```powershell
cargo test --no-default-features
cargo run --no-default-features -- simulate-thermal 25 30 1 1 1 10 10 1 prueba-termica
```
Los nueve parámetros son Tmin, Tmax, paso en °C, subida y bajada °C/min, meseta min, diámetro y espesor mm, directorio nuevo. Produce original.csv y convertido.csv, explícitamente marcados SIMULATION. La temperatura y el tiempo son virtuales. La simulación LCR heredada no modela dependencia térmica de la muestra. El barrido propuesto usa 100 Hz a 1 MHz con 4 intervalos por década; la fórmula original no fue recuperada.
El modo `simulate` anterior sigue disponible.

## Trazabilidad y límites
- Las 20 exportaciones originales propias están en `analisis/lvkit/` del ZIP de referencia v0.2, no en este repositorio. No son diagramas completos: faltan conexiones específicas, código de Formula Node y configuración de Express VIs.
- HP: Inicializar -> Impedance -> Display -> Trigger Setup; medir -> Signal Level & Frequency -> Send Trigger -> Fetch -> Scan From String. Formato `%.;%f,%f,%d`. Parser offline asume orden Cp,D,estado y rechaza estado distinto de cero conservadoramente, pendiente confirmación.
- Novus: constantes candidatas de dirección, no confirmadas por cableado: 30 (escala), 1 (temperatura), 0 (SP), 2 (potencia). Lectura Holding Register, escritura Single Holding Register. Grabar programa contiene 14,71,280,500,320,501,321,502,322,503,300; rutina de marcha/parada 47,72. No se implementan escrituras ni secuencias de control.
- Configuración serie contradictoria: temperatura 9600 sin paridad; inicialización y grabación 19200 sin paridad; potencia y SP 19200 paridad par. El parámetro U8=1 aparece sin etiqueta de conexión.
- Principal: espera inicial, cálculo geométrico, programación y arranque, bucle de lectura térmica y barrido, parada. Constante 0.2 asociada al bucle pero sus conexiones faltan. El modelo térmico de esta versión es propuesto, no verificado.
- Principal usa archivos LVM original y convertido; CSV actual es un formato nuevo, no compatible garantizado.
- Variante de prueba utiliza Dhacel y cálculo M' y M''; no se incorpora en esta versión.
- CLI v0.2 ejecutada en Windows; v0.3 requiere confirmar CI y prueba visual local.
## Necesario para equivalencia
Modelo exacto y configuración serie real del Novus; diagramas de LCR a T, Grabar programa, arrancar/parar, HP y Valores Decadas; capturas del panel; ejemplo LVM. Confirmar límites de seguridad del horno y estrategia de parada con supervisión local antes de activar hardware.
