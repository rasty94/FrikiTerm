# Calidad RDP en modo `auto`: calibración con redes simuladas

> **Todo lo de este documento es simulado.** Los números salen de un proxy TCP en proceso
> (latencia, ancho de banda y fluctuación impuestos sobre loopback) delante de un servidor
> `ironrdp-server` de pruebas. No hay Windows ni redes reales detrás. No sirven para afirmar nada
> sobre redes reales: sirven para comprobar que el regulador (`crates/friki-rdp/src/quality.rs`)
> se comporta de forma coherente y para detectar defectos de medida.

## El banco

`crates/friki-rdp/tests/banco_redes.rs`:

- **Proxy**: retardo por sentido con fluctuación uniforme (semilla fija, entrega monótona), ancho de
  banda por sentido con cola acotada (contrapresión, como el búfer de un router) y fases que cambian
  la red a mitad de sesión.
- **Servidor**: pantalla 1024x768 con 8 cambios de texto por segundo, eco de cada tecla (25 ms de
  «render») y una ráfaga de «vídeo» (12 fotogramas/s de 800x560 durante 2 s) a los 10 s y cada 25 s.
- **Cliente**: sesión `auto` real (`friki_rdp::run`), una pulsación cada 1,2–2,8 s, pintado
  instantáneo. Se registran los `Event::Stats` de cada segundo.

Ejecutarlo (unos 3 minutos; los siete escenarios corren en paralelo):

```text
FRIKI_RDP_BANCO_OUT=/ruta/salida cargo test -p friki-rdp --test banco_redes --release -- --ignored --nocapture
```

Imprime la tabla y deja un CSV por escenario (`t_s,rtt_ms,kbps,fps,lag_frames,busy_pct,nivel`).
Está en `#[ignore = "banco de redes, lento"]`: no corre en `cargo test` normal.

## Resultados con los umbrales actuales (ejecución del 15/12/2026)

Escenarios (RTT = ida y vuelta, ancho de banda en cada sentido). «Razonable» es el criterio que
puse yo antes de mirar: LAN/Wi‑Fi alta; ADSL media o alta; VPN baja o media; 3G/satélite baja.

| Escenario | Cambios de perfil | Último cambio (s) | Perfil final | % del tiempo low/med/high | RTT medido medio (ms) | kbit/s medio / p95 | Razonable |
|---|---|---|---|---|---|---|---|
| LAN, 1 ms, 1 Gbit/s | 0 | – | high | 0/0/100 | 25 | 1595 / 16135 | sí |
| Wi‑Fi, 5–15 ms, 50 Mbit/s | 0 | – | high | 0/0/100 | 32 | 1663 / 16101 | sí |
| ADSL/4G, 40–80 ms, 8 Mbit/s | 0 | – | high | 0/0/100 | 60 | 1325 / 7531 | sí |
| VPN, 120–200 ms, 3 Mbit/s | 2 | 17 | low | 78/4/18 | 87 | 894 / 2991 | sí |
| 3G/satélite, 300–600 ms, 1 Mbit/s | 2 | 17 | low | 78/4/18 | 309 | 778 / 1100 | sí |
| Wi‑Fi 50 s → VPN 50 s → Wi‑Fi 60 s | 4 | 132 | high | 19/8/73 | 48 | 1365 / 5352 | sí |
| Wi‑Fi con 4 s de congestión (300–400 ms, 1 Mbit/s) cada 20 s | 4 | 72 | high | 14/12/74 | 50 | 1628 / 15734 | sí |

Lo que dicen los datos:

1. **Decisiones finales correctas y sin oscilación** (0–2 cambios en las redes estables; la
   congestión y el cambio de red provocan lo esperado, bajar y volver a subir de uno en uno).
2. **La sonda de RTT («pulsación → siguiente cambio de pantalla») no mide el RTT.** En la LAN da
   25–30 ms: es el render del servidor (25 ms en el banco). En la VPN (160–185 ms reales con el
   render) da 50–75 ms casi siempre, porque con 8 cambios de pantalla por segundo uno ajeno que ya
   iba en camino resuelve la sonda antes de que llegue el eco. Solo las sondas «limpias» dan el
   valor real. Fracción de segundos con RTT < 60 / 60–120 / > 120 ms: LAN 100/0/0, ADSL 47/52/0,
   VPN 23/52/23, satélite 15/7/76.
3. **Consecuencia: reacción lenta a un empeoramiento.** En «Wi‑Fi → VPN» la bajada tardó 39 s desde
   el cambio; en las ráfagas de congestión, la primera tardó ~24 s. La bajada se disparó con
   sondas limpias aisladas (RTT 250 ms) y las 3 muestras seguidas de estrés exigen que la media
   móvil se mantenga alta.
4. **Ancho de banda (2,5 MB/s) no discrimina redes lentas**: una red de 3 Mbit/s satura en
   ~375 KB/s, muy por debajo del umbral; es una medida de demanda, no de saturación. Sin el RTT,
   la VPN no se detecta (en la Wi‑Fi, una ráfaga de ~16 Mbit/s es normal y no debe bajar nada).
5. **Perfil inicial**: el banco no puede probarlo. El RTT de conexión es el del `connect()` TCP y
   en loopback el proxy acepta al instante (el apretón de manos lo completa el kernel, no se puede
   retrasar). Por eso todas las sesiones del banco arrancan en alta. La regla (< 40 / < 120 ms)
   está cubierta con una prueba unitaria.

## Qué se intentó cambiar y se descartó

- **Sustituir la media móvil por el máximo de las últimas 4 sondas** (ataca el punto 2). Mismo
  banco:

  | Escenario | Cambios | Final | % low/med/high | Veredicto |
  |---|---|---|---|---|
  | LAN / Wi‑Fi | 0 / 0 | high / high | 0/0/100 | igual |
  | ADSL/4G | 2 | **low** | 78/4/18 | peor: una ráfaga con cola (RTT genuino de 131 ms) dispara la bajada y no se vuelve a subir |
  | VPN | 2 | low | 87/4/9 | mejor (bajada a los 10 s en vez de 17) |
  | Satélite | 2 | low | 82/4/14 | igual |
  | Wi‑Fi → VPN → Wi‑Fi | 4 | high | 37/8/55 | mejor (bajada a los 59 s en vez de 89) |
  | Congestión periódica | **7** | medium | 22/40/38 | peor: más oscilación |

  Mejora la detección en VPN pero rompe ADSL y oscila más: **descartado**.
- **Subir `RTT_CALM_MS` de 60 a 90 ms** (porque en ADSL solo el 47 % de las sondas baja de 60 ms,
  así que 10 calmas seguidas son raras). Se probó repitiendo las series grabadas por el regulador
  (sin bucle cerrado): en ADSL sube de low a high, pero en la VPN pasa de 2 a 6 cambios porque las
  sondas contaminadas (50–75 ms) parecen calma. **Descartado**: no se ha tocado ningún umbral.

Conclusión: con estos datos **no hay ajuste de umbrales ni de histéresis que mejore todos los
escenarios**; el problema es la medida de RTT, no los números.

## Medida de RTT mejor: lo que permite IronRDP (no aplicado)

Lo revisado en `~/.cargo/registry/src/*/ironrdp-*`:

- `AutoDetectRequest::RttRequest` / `AutoDetectResponse::RttResponse` (`ironrdp-pdu`, respondido
  por `ironrdp-session`): lo **inicia el servidor**; el cliente solo responde, y no se puede pedir.
  Además `ironrdp-session` solo publica `NetworkCharacteristicsResult` (RTT y ancho de banda
  calculados por el servidor) si el servidor lo envía; el cliente ya anuncia
  `SUPPORT_NET_CHAR_AUTODETECT`. Es una fuente gratuita a aprovechar si un servidor real la manda,
  pero no se puede garantizar ni probar sin Windows.
- Canal `echo` (`ironrdp-echo`): igual, la petición la hace el servidor (`EchoServer`); el cliente
  es el que contesta. No es una sonda iniciada por el cliente.
- `RefreshRectangle` de 1×1 píxel (`ShareDataPdu::RefreshRectangle`, accesible vía
  `ActiveStage::encode_static`): sí lo inicia el cliente y la respuesta es una actualización
  localizada, sin render de aplicación. Pero IronRDP advierte de que algunos servidores Microsoft
  lo manejan mal (por eso su `request_full_redraw` prefiere `SuppressOutput`), y el banco no puede
  validar nada de eso. **Propuesta**: probarlo contra un Windows real con el registro de medidas
  (abajo) antes de cambiar la sonda. No se aplica a ciegas.

## Registrar las medidas para calibrar con redes reales

Con la variable de entorno `FRIKI_RDP_STATS=/ruta/fichero.csv` al arrancar la app, cada sesión RDP
añade una línea por segundo (cabecera la primera vez; `# sesion nueva` al reabrir):

```text
t_s,rtt_ms,kbps,fps,lag_frames,busy_pct,negociado,nivel,auto
```

`t_s` es el tiempo desde que empieza la sesión; `rtt_ms` está vacío mientras no hay sonda; `kbps`
son los kbit/s recibidos; `fps` los fotogramas enviados a la interfaz por segundo; `lag_frames`
los enviados y aún sin pintar; `busy_pct` la ocupación de decodificar y pintar (%); `negociado` es
el perfil negociado al conectar; `nivel`, el perfil en caliente que decide el regulador; `auto`
es 1 en modo automático. **Solo números y nombres de perfil**: ni host, usuario, contenido de
pantalla ni portapapeles. Sin la variable no se escribe nada. Para analizar una sesión real basta
repetir la tabla de arriba sobre ese CSV.

## Pruebas automáticas

En `quality.rs` (`cargo test -p friki-rdp`): las series de LAN, Wi‑Fi, ADSL, VPN y satélite grabadas
por el banco (ver arriba) se pasan por la función de decisión y se exige: LAN/Wi‑Fi siempre en alta;
ADSL sin bajar a baja y recuperando desde baja; VPN y satélite en baja antes de 30 s y sin subir
después; cambio buena → mala → buena sin más de 4 cambios; y el perfil inicial por latencia de
conexión. El banco con el proxy es la prueba `#[ignore]` de arriba.

## Límites del banco

- Loopback + retardos artificiales: sin pérdida de paquetes, sin reordenación, sin el control de
  congestión de TCP de un camino real, sin la cola de un módem real.
- El servidor es `ironrdp-server`, no Windows: no emite la carga ni los tiempos de un Windows
  real, ni `NetworkCharacteristicsResult`.
- La carga (ambiente de 8 cambios/s, ráfagas de vídeo periódicas, una pulsación cada ~2 s) es
  inventada y la sonda de RTT depende mucho de ella.
- El pintado de la interfaz se simula instantáneo: la señal de «retraso de pintado» y la carga de
  pintado no se han ejercitado.
- No se probó el perfil inicial por RTT de conexión (el proxy no puede retrasar el `connect`).
