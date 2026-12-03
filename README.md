# LCR a T — migración Rust v0.2
Prototipo offline; no es aún un reemplazo del sistema de laboratorio. Sin dependencias Rust externas.
No se comunica con instrumentos ni escribe registros de horno.

## Ejecutar (Windows, PowerShell, con Rust instalado)
```powershell
cargo test
cargo run -- simulate-thermal 25 30 1 1 1 10 10 1 prueba-termica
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
- Compilación y pruebas Rust no ejecutadas en el entorno de generación: no hay cargo/rustc.
## Necesario para equivalencia
Modelo exacto y configuración serie real del Novus; diagramas de LCR a T, Grabar programa, arrancar/parar, HP y Valores Decadas; capturas del panel; ejemplo LVM. Confirmar límites de seguridad del horno y estrategia de parada con supervisión local antes de activar hardware.
