# Protocolo 1

Lo que ymd y `ymd-karaoke` se dicen. El programa hace una sola cosa por ejecución, según su primera palabra:

| Palabra | Qué hace |
|---|---|
| `prepare` | Deja una canción lista para cantar: dos pistas comprimidas, notas y pulso |
| `sing` | Hace sonar la canción y escucha al micrófono |
| `listen` | Solo escucha al micrófono, para ver su nivel antes de cantar |
| `delay` | Mide el retraso entre la salida de sonido y el micrófono |
| `devices` | Dice qué micrófonos y salidas hay |

`ymd-karaoke --version` escribe `ymd-karaoke` y la versión. Todas las demás ejecuciones llevan `--protocol 1`.

**Salida.** Un objeto JSON por línea en `stdout`, en UTF-8 y de menos de 1 KB, salvo el de `devices`, que llega a 64 KB. `stderr` no forma parte del protocolo: ahí pueden escribir las librerías de sonido del sistema.

**Final.** Salió bien solo si la última línea es `done` **y** el código de salida es 0. Con un error, la última línea es `error` y el código no es 0. Si no hay ninguna de las dos, el programa se cayó.

**Tiempos.** Siempre en milisegundos enteros. `ms` es un lugar de la canción, contado desde su inicio.

**Notas.** En semitonos MIDI con decimales: 69 es el la de 440 Hz y 60 el do central.

## `prepare`

```
ymd-karaoke prepare --protocol 1 --voice voice.pcm --instrumental instrumental.pcm --out carpeta
```

| Argumento | Qué es |
|---|---|
| `--voice`, `--instrumental` | Lo que deja `ymd-separate`: muestras de 16 bits, estéreo, 44,1 kHz, sin cabecera. Las dos duran lo mismo, y no más de 20 minutos |
| `--out` | Una carpeta que ya existe y donde no están los tres archivos |

Escribe tres archivos. No son válidos hasta que dice `done`: si no llega a decirlo, ymd borra la carpeta.

| Archivo | Qué es |
|---|---|
| `voice.opus` | La voz original. Ogg Opus, estéreo, 48 kHz, unos 64 kbit/s |
| `instrumental.opus` | La música sin voz. Ogg Opus, estéreo, 48 kHz, unos 128 kbit/s |
| `song.json` | La melodía, las notas, el pulso y el volumen |

Una canción de 4 minutos ocupa unos 6 MB.

Dice `ready`, `progress` varias veces y `done`:

```json
{"type":"ready","protocol":1,"total":480}
{"type":"progress","done":12,"total":480}
{"type":"done"}
```

`total` y `done` son partes del trabajo, no segundos. Sirven para una barra.

### `song.json`

```json
{
  "version": 1,
  "ms": 241300,
  "melody": { "pitch": [null, 57.1, 57.3], "sure": [0, 93, 95] },
  "notes": [[12340, 12610, 57.1], [12610, 13020, 59.0]],
  "bpm": 121.5,
  "beats": [512, 1006, 1499],
  "loudness": [0, 0.31, 0.62]
}
```

| Campo | Qué es |
|---|---|
| `version` | Sube si cambia la forma de este archivo. Con otra, la canción se prepara de nuevo |
| `ms` | Cuánto dura |
| `melody` | Lo que canta la voz, **un valor cada 10 ms**: con esto se cuentan los puntos. `pitch` es la altura, o `null` donde la voz calla. `sure` dice qué tan claro es el tono, de 0 a 100. Las dos listas miden lo mismo |
| `notes` | La melodía para dibujarla como barras: inicio, fin y altura. En orden y sin pisarse. Puede estar vacía. No sirve para los puntos |
| `bpm`, `beats` | Los golpes del pulso. **Las dos son `null` si el pulso no es claro**: entonces el escenario sigue `loudness` |
| `loudness` | El volumen de la música, de 0 a 1, diez veces por segundo. Siempre está |

El archivo no trae la letra: sus tiempos los pone ymd. Con ellos decide **qué palabras solo piden ritmo**: aquellas donde menos de la mitad de los valores de `sure` llega a 70.

## `sing`

```
ymd-karaoke sing --protocol 1 --song carpeta [--microphone ID] [--output ID]
                 [--music 0.8] [--voice 0.2] [--delay 0]
```

| Argumento | Qué es |
|---|---|
| `--song` | La carpeta que dejó `prepare` |
| `--microphone`, `--output` | Un `id` de `devices`. Sin ellos, los que el sistema use por defecto |
| `--music`, `--voice` | El volumen de la música y el de la voz original, de 0 a 1. El programa ya aplica la curva del oído. Sin ellos, 0.8 y 0 |
| `--delay` | El retraso de estos dispositivos, de -500 a 1000. Se resta al lugar de cada `voice` |

Empieza **en pausa** y con el micrófono cerrado: no suena ni se oye nada hasta `play`.

### Órdenes

Un objeto JSON por línea en `stdin`, de menos de 1 KB:

| Orden | Qué hace |
|---|---|
| `{"do":"play","microphone":true}` | Abre el micrófono y luego hace sonar la canción. Con `false` se canta sin micrófono ni puntos. La cuenta atrás la hace ymd antes de mandarla. Si ya suena, no hace nada |
| `{"do":"pause"}` | Pausa y cierra el micrófono |
| `{"do":"seek","ms":0}` | Va a otro lugar, y sigue sonando o en pausa como estaba. Si sonaba y es el final, la canción termina |
| `{"do":"volume","music":0.8,"voice":0.2}` | Cambia los dos volúmenes |
| `{"do":"delay","ms":120}` | Cambia el retraso, para ajustarlo de oído |
| `{"do":"alive"}` | No hace nada: dice que ymd sigue ahí |
| `{"do":"stop"}` | Termina ya |

Una orden que no se entiende termina el programa con `internal`: es un fallo de ymd.

**El latido.** Mientras suena, ymd manda alguna orden al menos cada segundo; si no tiene otra, `alive`. Si pasan 2 s sin ninguna, el programa cierra el micrófono y se pausa solo. Si pasan 30 s, en pausa o no, termina con `silence`. Si se cierra `stdin`, termina en el momento. Quien manda `alive` debe saber que la pantalla de cantar sigue a la vista: un latido automático que sobreviva a la ventana dejaría el micrófono abierto.

**Si el programa se traba** con el micrófono abierto, por ejemplo en el controlador de un dispositivo o porque ymd no lee lo que dice, se cierra de golpe: a los 3 s de un `pause` que no pudo cumplir, o a los 10 s de estar trabado. Eso cierra el micrófono, y ymd lo ve como una caída: no hay `done` ni `error`.

### Lo que dice

```json
{"type":"ready","protocol":1,"ms":241300}
{"type":"playing","ms":0,"microphone":true}
{"type":"position","ms":100}
{"type":"voice","ms":133,"note":57.12,"level":0.61}
{"type":"voice","ms":166,"note":null,"level":0.08}
{"type":"paused","ms":5210,"why":"asked"}
{"type":"done","ended":true}
```

| Línea | Cuándo |
|---|---|
| `ready` | Una vez, la primera. Ya se puede mandar `play` |
| `playing` | Ya suena. `microphone` dice si el micrófono está abierto. También después de `seek`, si sonaba |
| `position` | Unas 10 veces por segundo mientras suena: lo que se oye **ahora**, no lo que se mandó a la tarjeta de sonido. Entre dos, la ventana avanza sola |
| `voice` | Unas 30 veces por segundo mientras el micrófono está abierto. `ms` es el lugar de la canción que se oía al cantar, ya corregido con el retraso. `note` es `null` si no hay un tono claro. `level` es el volumen de la voz, de 0 a 1 |
| `paused` | Ya no suena y **el micrófono ya está cerrado**. También después de `seek`, si estaba en pausa |
| `done` | La última. `ended` es `true` si la canción llegó al final y `false` si se pidió `stop` |

Las `voice` y `position` que llegan antes de un `playing` o `paused` son del lugar anterior. Una `voice` puede llegar hasta 100 ms después de la `position` del mismo momento.

**`level`** va en decibelios: 0 es -60 dB o menos y 1 es lo más fuerte que cabe, así que 0.3 son 18 dB. El programa ya quitó lo que sale de los parlantes y entra al micrófono, porque sabe qué está sonando. Con quien calla, `level` queda en 0 aunque la música se cuele. Cuánto llega de los parlantes lo aprende con la música, en los ratos en que la voz original calla: tarda medio segundo de esos ratos. Por eso quien canta igual que la voz original se oye aunque ella suene, a cualquier volumen. Sin música con la que comparar, como en un comienzo a capela o con `--music` en 0, puede tomar por fuga a quien la copia muy de cerca.

**Desde qué volumen cuenta una voz** lo decide ymd al contar los puntos: hasta 18 dB por debajo del percentil 90 de quien canta. Ese percentil se calcula con el `level` de cada `voice` que trae `note`. Mientras no hay voz arranca en 0.67 (-20 dB), con el peso de 2 s de canto, y así una voz más baja o más alta lo corrige en pocos segundos. Si antes se usó `listen`, es mejor arrancar con el percentil que se vio ahí.

`why` dice por qué se pausó:

| `why` | Qué pasó | Qué puede hacer ymd |
|---|---|---|
| `asked` | Se pidió | Nada |
| `microphone` | No se pudo abrir el micrófono, o se desconectó | Ofrecer **Intentar otra vez** o seguir sin micrófono (`"microphone":false`) |
| `permission` | El sistema no deja usar el micrófono | Decir cómo darle permiso |
| `output` | No se pudo abrir la salida de sonido, o se desconectó | Ofrecer **Intentar otra vez** |
| `silence` | Pasaron 2 s sin órdenes: ymd se trabó o el equipo se suspendió | Quedarse en pausa |

`play` abre de nuevo lo que falte. Para usar otro dispositivo se empieza otro `sing`.

**Lo que nunca hace.** No escribe ningún archivo, no usa la red, y la voz no sale del programa: solo `note` y `level`.

## `listen`

```
ymd-karaoke listen --protocol 1 [--microphone ID]
```

Abre el micrófono en el momento y dice `ready`, y luego `voice` unas 30 veces por segundo, sin `ms`. Acepta `alive` y `stop`, con el mismo latido, pero aquí a los 2 s termina con `silence`. Si el micrófono no se puede abrir o se desconecta, termina con `microphone` o `permission`.

```json
{"type":"ready","protocol":1}
{"type":"voice","note":null,"level":0.12}
{"type":"done","ended":false}
```

## `delay`

```
ymd-karaoke delay --protocol 1 [--microphone ID] [--output ID] [--volume 0.5]
```

Hace sonar 8 tonos cortos durante unos 6 s y los busca en el micrófono. Acepta `alive` y `stop`, con el mismo latido de `listen`.

```json
{"type":"ready","protocol":1,"total":8}
{"type":"progress","done":1,"total":8}
{"type":"delay","ms":137}
{"type":"done","ended":true}
```

`ms` es lo que se le da a `--delay` con estos dos dispositivos. Si no se oyen bastantes tonos, o cada uno llega con un retraso distinto, termina con `unheard`: con audífonos es lo normal, porque el micrófono no los oye.

## `devices`

```
ymd-karaoke devices --protocol 1
```

No abre ninguno: solo pregunta al sistema cuáles hay.

```json
{"type":"devices","protocol":1,"microphones":[{"id":"wasapi:{0.0.1…}","name":"Micrófono (Realtek)","default":true}],"outputs":[]}
{"type":"done"}
```

`id` sirve para `--microphone` y `--output`, y para guardar el retraso de cada pareja. Los nombres pueden llevar el de una persona, así que no van a ningún registro.

## Errores

```json
{"type":"error","kind":"song","detail":"the song has another version"}
```

`detail` es para un reporte: en inglés, sin rutas, nombres de dispositivos ni argumentos.

| `kind` | Qué pasó | Qué hacer |
|---|---|---|
| `audio` | `prepare` no puede leer las pistas, o no tienen el formato pedido | Separar la canción de nuevo |
| `song` | Lo que dejó `prepare` falta, está dañado o es de otra versión | Preparar la canción de nuevo |
| `microphone` | No hay micrófono, no se pudo abrir o se desconectó | Elegir otro |
| `permission` | El sistema no deja usar el micrófono | Darle permiso |
| `output` | No hay salida de sonido, no se pudo abrir o se desconectó | Elegir otra |
| `unheard` | `delay` no oyó los tonos | Ajustar el retraso a mano |
| `silence` | Pasó el tiempo del latido sin órdenes | Nada: ymd no estaba |
| `memory`, `disk` | No alcanzó la memoria o el disco | Liberar espacio |
| `internal` | Un fallo del programa, o una orden o un argumento que no entiende | Reportarlo |

## Para probar sin sonido

Lo usan las pruebas de este repositorio y sirven para las de ymd:

| Argumento | Qué hace |
|---|---|
| `--output silent` | Una salida que no suena, con su propio reloj |
| `--microphone-file voz.pcm` | Un archivo en vez del micrófono, con el formato de `prepare`. En `sing` va con la canción: en el segundo 10 se oye el segundo 10 del archivo. Un segundo después de acabarse, se comporta como un micrófono desconectado |

## Cambios

Agregar un campo, una línea o un `why` nuevos no cambia el número: ymd ignora lo que no conoce. Quitar o cambiar algo lo sube.
