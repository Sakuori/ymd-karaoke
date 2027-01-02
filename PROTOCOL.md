# Protocolo 1

Lo que ymd y `ymd-karaoke` se dicen. El programa hace una sola cosa por ejecución, según su primera palabra:

| Palabra | Qué hace |
|---|---|
| `prepare` | Deja una canción lista para cantar: dos pistas comprimidas, notas y pulso |
| `sing` | Hace sonar la canción y escucha al micrófono |
| `hear` | Hace sonar la canción con la voz de alguien que la canta en otro equipo |
| `listen` | Solo escucha al micrófono, para ver su nivel antes de cantar |
| `delay` | Mide el retraso entre la salida de sonido y el micrófono |
| `devices` | Dice qué micrófonos y salidas hay |
| `template` | Deja lo necesario para dibujar un personaje |
| `character` | Revisa un personaje dibujado y deja lo que ymd enseña |
| `stage-template` | Deja lo necesario para dibujar un escenario |
| `stage` | Revisa un escenario dibujado y deja lo que ymd enseña |
| `art` | Deja los dibujos que vienen con Karaoke: tres escenarios y dos personajes |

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
                 [--music 0.8] [--voice 0.2] [--delay 0] [--key 0] [--share 1]
                 [--clean 1]
```

| Argumento | Qué es |
|---|---|
| `--song` | La carpeta que dejó `prepare` |
| `--microphone`, `--output` | Un `id` de `devices`. Sin ellos, los que el sistema use por defecto |
| `--music`, `--voice` | El volumen de la música y el de la voz original, de 0 a 1. El programa ya aplica la curva del oído. Sin ellos, 0.8 y 0 |
| `--delay` | El retraso de estos dispositivos, de -500 a 1000. Se resta al lugar de cada `voice` y de cada `sound` |
| `--key` | Cuántos semitonos más aguda suena la canción, o más grave si es negativo: un entero de -6 a 6. Se mueven la música y la voz original, a la misma velocidad. Sin él, 0: como se grabó |
| `--share` | Con `1` dice también la voz, en líneas `sound`, para que otros la oigan. Con `0` dice solo el lugar hasta que se pida con `share`. Sin él no hay `sound` ni forma de pedirlo |
| `--clean` | Con `1` quita de lo que oye el micrófono el ruido que no para, como un ventilador. Con `0`, o sin él, lo deja como está. No se cambia mientras se canta |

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
| `{"do":"key","semitones":-2}` | Cambia el tono, con los mismos valores que `--key`. Si sonaba, sigue en el mismo lugar con un corte corto y el micrófono abierto, y dice otra vez `playing`. En pausa no dice nada. Si ya era ese, no hace nada. De varias seguidas cuenta solo la última |
| `{"do":"share","on":false}` | Deja de compartir la voz en el momento, y descarta lo que estaba por salir. Con `true` empieza de nuevo, sin nada de lo que se dijo antes de la orden. Sin `--share` es un error |
| `{"do":"alive"}` | No hace nada: dice que ymd sigue ahí |
| `{"do":"stop"}` | Termina ya |

Una orden que no se entiende termina el programa con `internal`: es un fallo de ymd.

**El latido.** Mientras suena, ymd manda alguna orden al menos cada segundo; si no tiene otra, `alive`. Si pasan 2 s sin ninguna, el programa cierra el micrófono y se pausa solo. Si pasan 30 s, en pausa o no, termina con `silence`. Si se cierra `stdin`, termina en el momento. Quien manda `alive` debe saber que la pantalla de cantar sigue a la vista: un latido automático que sobreviva a la ventana dejaría el micrófono abierto.

**Si el programa se traba** con el micrófono abierto, por ejemplo en el controlador de un dispositivo o porque ymd no lee lo que dice, se cierra de golpe: a los 3 s de un `pause` que no pudo cumplir, o a los 10 s de estar trabado. Eso cierra el micrófono, y ymd lo ve como una caída: no hay `done` ni `error`. Sin el micrófono abierto, ymd puede terminarlo cuando quiera, y se cierra de golpe solo si ymd ya no está: a los 10 s de estar trabado si cerró `stdin`, o a los 30 s sin órdenes.

### Lo que dice

```json
{"type":"ready","protocol":1,"ms":241300}
{"type":"playing","ms":0,"microphone":true}
{"type":"position","ms":100}
{"type":"voice","ms":133,"note":57.12,"level":0.61}
{"type":"voice","ms":166,"note":null,"level":0.08}
{"type":"sound","ms":203,"opus":["eAuC…","eJk1…","eGp0…","eF3x…","eKw9…"]}
{"type":"paused","ms":5210,"why":"asked"}
{"type":"done","ended":true}
```

| Línea | Cuándo |
|---|---|
| `ready` | Una vez, la primera. Ya se puede mandar `play` |
| `playing` | Ya suena. `microphone` dice si el micrófono está abierto. También después de `seek` y de `key`, si sonaba |
| `position` | Unas 10 veces por segundo mientras suena: lo que se oye **ahora**, no lo que se mandó a la tarjeta de sonido. Entre dos, la ventana avanza sola |
| `voice` | Unas 30 veces por segundo mientras el micrófono está abierto. `ms` es el lugar de la canción que se oía al cantar, ya corregido con el retraso. `note` es `null` si no hay un tono claro. `level` es el volumen de la voz, de 0 a 1 |
| `sound` | Solo con `--share`, 10 veces por segundo mientras suena. Se explica abajo |
| `paused` | Ya no suena y **el micrófono ya está cerrado**. También después de `seek`, si estaba en pausa |
| `done` | La última. `ended` es `true` si la canción llegó al final y `false` si se pidió `stop` |

Las `voice`, `position` y `sound` que llegan antes de un `playing` o `paused` son del lugar anterior. Una `voice` puede llegar hasta 100 ms después de la `position` del mismo momento.

**`note` es siempre de la canción como se grabó**, suene en el tono que suene: con la canción 2 semitonos más aguda, a lo que oye le resta 2. Por eso `song.json`, las barras y los puntos no cambian con el tono, y quien sigue en el tono de antes desafina. Tras un `key`, lo que se cantó con el tono anterior y llega tarde por el retraso no se dice.

`hear` no tiene tono y suena siempre como se grabó. Con `--share`, quien oye tendría la voz en un tono y la música en otro: ymd no los usa juntos.

**`level`** va en decibelios: 0 es -60 dB o menos y 1 es lo más fuerte que cabe, así que 0.3 son 18 dB. El programa ya quitó lo que sale de los parlantes y entra al micrófono, porque sabe qué está sonando. Con quien calla, `level` queda en 0 aunque la música se cuele. Cuánto llega de los parlantes lo aprende con la música, en los ratos en que la voz original calla: tarda medio segundo de esos ratos. Por eso quien canta igual que la voz original se oye aunque ella suene, a cualquier volumen. Sin música con la que comparar, como en un comienzo a capela o con `--music` en 0, puede tomar por fuga a quien la copia muy de cerca.

**Con `--clean 1`**, `note` y `level` son de lo que queda sin el ruido de la sala, y llegan igual de pronto. Lo aprende de los momentos en que nadie canta: tarda 1,3 s, y entre 10 y 17 s si el ruido tiene un tono propio, como el de una aspiradora, o si empieza a media canción. Mientras no hay nadie, `level` es 0; sigue oyéndose 0,8 s después de la última nota, para no cortar una palabra. No quita otra voz, ni un televisor, ni golpes sueltos. En una sala callada y sin parlantes no cambia nada. Tras una pausa sigue con lo que aprendió.

**Desde qué volumen cuenta una voz** lo decide ymd al contar los puntos: hasta 18 dB por debajo del percentil 90 de quien canta. Ese percentil se calcula con el `level` de cada `voice` que trae `note`. Mientras no hay voz arranca en 0.67 (-20 dB), con el peso de 2 s de canto, y así una voz más alta lo corrige en pocos segundos. **Durante la canción nunca baja de donde arrancó:** si nadie canta, lo que se oye son los parlantes, que llegan a 0.33. Para una voz más baja hace falta `listen`, donde no suena música: con 2 s de voz ahí, se arranca con el percentil que se vio.

`why` dice por qué se pausó:

| `why` | Qué pasó | Qué puede hacer ymd |
|---|---|---|
| `asked` | Se pidió | Nada |
| `microphone` | No se pudo abrir el micrófono, o se desconectó | Ofrecer **Intentar otra vez** o seguir sin micrófono (`"microphone":false`) |
| `permission` | El sistema no deja usar el micrófono | Decir cómo darle permiso |
| `output` | No se pudo abrir la salida de sonido, o se desconectó | Ofrecer **Intentar otra vez** |
| `silence` | Pasaron 2 s sin órdenes: ymd se trabó o el equipo se suspendió | Quedarse en pausa |

`play` abre de nuevo lo que falte. Para usar otro dispositivo se empieza otro `sing`.

### La voz para otros

Con `--share`, cada `sound` trae 100 ms de voz:

| Campo | Qué es |
|---|---|
| `ms` | El lugar de la canción donde va la primera muestra que sale de los paquetes, ya corregido con el retraso, como en `voice` |
| `opus` | Cinco paquetes de Opus de 20 ms, seguidos: mono, 48 kHz, unos 24 kbit/s, en base64 con relleno. Ninguno pasa de 130 bytes |

**`"opus":[]`** son 100 ms sin voz: nadie canta, no se comparte, o se canta sin micrófono. La línea llega igual, para que quien oye sepa por dónde va la canción.

**El lugar no siempre avanza 100 ms.** Si el sonido se corta un momento en el equipo de quien canta, porque está muy ocupado, la siguiente puede empezar antes de donde terminaba la anterior: es donde sigue la canción. Hay que llevarlas todas igual.

Una `sound` sale entre 0,2 y 0,3 s después de cantada. Ese rato sirve para saber si lo que se oyó era una voz: lo que sale de los parlantes no se comparte cuando nadie canta, y el comienzo de una palabra no se pierde. Mientras alguien canta, lo que se cuele va con su voz. En el primer medio segundo de música todavía no se sabe cuánto se cuela, y no se comparte nada. Si además suena la voz original por parlantes, puede tomarla por alguien en los primeros 3 s.

Con `--clean 1`, la voz sale sin el ruido y cada `sound` tarda lo mismo. Si nadie canta no se comparte nada, aunque haya ruido: se abre cuando hay una voz segura y tan fuerte como la de siempre, desde un momento antes, y se cierra 1 s después de la última, o a los 0,1 s si `level` queda en 0.

Después de `{"do":"share","on":false}` puede llegar una `sound` con voz que ya se había escrito. Todas las siguientes van vacías.

**Lo que nunca hace.** No escribe ningún archivo ni usa la red. Sin `--share`, la voz no sale del programa: solo `note` y `level`. Con él, sale por `stdout`, y quien la lleva a otros es ymd. `listen` y `delay` nunca la comparten. Con `--clean` guarda en memoria cuánto suena el ruido de la sala en cada tono, que no es sonido y no dice nada de la voz. Se va con el programa.

## `hear`

```
ymd-karaoke hear --protocol 1 --song carpeta [--output ID]
                 [--music 0.8] [--voice 1] [--shift 0]
```

Hace sonar la música de la copia propia con la voz que ymd le trae de otro equipo, cada una en su lugar. **No abre el micrófono**: no hay argumento ni orden para eso.

| Argumento | Qué es |
|---|---|
| `--song`, `--output` | Como en `sing`. De la canción usa solo la música |
| `--music`, `--voice` | El volumen de la música y el de quien canta, de 0 a 1. Sin ellos, 0.8 y 1 |
| `--shift` | Cuántos milisegundos después empieza la copia propia que la del anfitrión, de -60000 a 60000. Negativo si empieza antes |

**`ms` es siempre un lugar de la canción del anfitrión**, en las órdenes y en las líneas. También el de `ready`, que es lo que dura ahí la copia propia.

### Órdenes

De menos de 4 KB. Una más larga se descarta sin terminar el programa.

| Orden | Qué hace |
|---|---|
| `{"do":"sound","ms":12300,"opus":["…"]}` | 100 ms de voz, como los dijo `sing`. Con `"opus":[]` marca el lugar, y la música sigue |
| `{"do":"volume","music":0.8,"voice":1}` | Cambia los dos volúmenes |
| `{"do":"pause"}` | Pausa y olvida la voz que tenía. Es lo que se manda cuando quien canta se pausa o va a otro lugar. La próxima `sound` empieza de nuevo |
| `{"do":"end"}` | Ya no viene más voz. Suena lo que queda y termina con `"ended":true` |
| `{"do":"alive"}`, `{"do":"stop"}` | Como en `sing` |

**No hay `play`.** Empieza solo cuando tiene 600 ms de voz por delante. Ese es el colchón, y es el mismo después de un salto o de un corte.

**`end`.** Si la voz termina a menos de 2 s del final, la canción suena hasta el final. Si quien canta la dejó antes, termina con la última voz.

**El latido** es el de `sing`: a los 2 s sin ninguna orden se pausa con `silence`, y a los 30 s termina. `sound` también cuenta.

**Lo que llega es de otra persona.** Una `sound` con un lugar fuera de la canción, más de cinco paquetes, algo que no es base64, un número que no es entero, un campo de más o cualquier otro valor que no va ahí se descarta: no abre la salida, y solo cuenta para el latido. Las demás órdenes que no se entienden son un error, como en `sing`. Un paquete que no es Opus de 20 ms cuenta como perdido. La voz nunca pasa de un volumen parecido al de una canción fuerte, mande lo que mande.

### Lo que dice

Lo mismo que `sing`, sin `voice` ni `sound`. `playing` lleva siempre `"microphone":false`.

```json
{"type":"ready","protocol":1,"ms":241300}
{"type":"playing","ms":12300,"microphone":false}
{"type":"position","ms":12400}
{"type":"paused","ms":15210,"why":"waiting"}
{"type":"done","ended":true}
```

**Cómo sigue a quien canta:**

| Qué pasa | Qué hace |
|---|---|
| La voz tiembla en el camino, o los relojes de los dos equipos no van igual | Busca ir entre 0,4 y 1,4 s detrás de la última voz, lo menos que el camino permita. Para eso la canción va hasta 5 milésimas más rápida o más lenta, que no se nota |
| Falta un trozo | Lo completa hasta 100 ms, y luego calla. La música sigue |
| Un trozo llega tarde | No suena |
| Queda a más de 1,5 s de la última voz, o toda llega tarde durante un segundo, o se corta y vuelve cuatro veces en 3 s, o quien canta vuelve atrás sin que llegue el `pause` | Salta, adelante o atrás, con un fundido corto, y dice otra vez `playing` con el lugar nuevo |
| La voz se corta | La música sigue 2 s y se pausa con `waiting`. Cuando vuelve, sigue sola. Medio segundo después, si con la voz que llegó junta quedó más de 0,2 s por detrás de su colchón, salta una vez |

`why` tiene aquí estos valores:

| `why` | Qué pasó | Qué puede hacer ymd |
|---|---|---|
| `asked` | Se pidió | Nada |
| `waiting` | La voz dejó de llegar | Decir que se espera a quien canta |
| `output` | No se pudo abrir la salida de sonido, o se desconectó | Decirlo. Mientras llegue voz lo intenta otra vez cada 2 s, sin repetirlo |
| `silence` | Pasaron 2 s sin órdenes | Nada: sigue con la próxima `sound` |

## `listen`

```
ymd-karaoke listen --protocol 1 [--microphone ID] [--clean 1]
```

Abre el micrófono en el momento y dice `ready`, y luego `voice` unas 30 veces por segundo, sin `ms`. Acepta `alive` y `stop`, con el mismo latido, pero aquí a los 2 s termina con `silence`. Si el micrófono no se puede abrir o se desconecta, termina con `microphone` o `permission`. `--clean` es como en `sing`: para probar el micrófono como se va a oír en la canción.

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

## `template`

```
ymd-karaoke template --protocol 1 --out carpeta
```

Deja tres archivos en una carpeta que ya existe y donde no están: no escribe encima de ninguno. Dice `ready` y `done`.

| Archivo | Qué es |
|---|---|
| `sheet.png` | La hoja donde se pinta: 2048×1280, transparente |
| `guide.png` | La misma hoja con las casillas y las articulaciones, para ponerla de capa debajo |
| `character.json` | Los datos, con los colores de siempre, sin puntos y con el nombre y el autor vacíos |

### La hoja

Cada pieza se pinta en su casilla, sin tocar su borde. Un píxel es una unidad del personaje, que mide 1130 de alto. `R` es el lado del micrófono, a la derecha de quien mira.

| Pieza | Casilla (x, y, ancho, alto) | Articulación, dentro de la casilla |
|---|---|---|
| `head` | 0, 0, 640, 640 | Cuello: 320, 540 |
| `torso` | 640, 0, 512, 640 | Cadera: 256, 500 |
| `legR` | 1152, 0, 448, 640 | Cadera: 200, 90 |
| `legL` | 1600, 0, 448, 640 | Cadera: 248, 90 |
| `armR` | 0, 640, 400, 640 | Hombro: 200, 90 |
| `armL` | 400, 640, 400, 640 | Hombro: 200, 90 |
| `foreR` | 800, 640, 400, 640 | Codo: 200, 550 |
| `foreL` | 1200, 640, 400, 640 | Codo: 200, 90 |

Con `armL` o `legL` vacía se usa la de `R` en espejo. Las otras seis son obligatorias. De 1600 en adelante, en la segunda fila, no se pinta nada.

### `character.json`

```json
{
  "version": 1,
  "name": "Luna",
  "author": "Ana",
  "license": "CC-BY-4.0",
  "face": {
    "ink": "#2a1840", "white": "#fffaf0", "iris": "#6b3fb0", "brow": "#3b2358",
    "lips": "#5a1f3f", "tongue": "#ee7f7a", "eye": [19, 27]
  },
  "points": { "mouth": [338, 452] }
}
```

Todo es obligatorio menos `points`, y un campo que no está aquí se rechaza.

| Campo | Qué se admite |
|---|---|
| `name`, `author` | De 1 a 40 caracteres, sin contar los espacios de los lados. Sin saltos de línea, controles ni los que cambian la dirección del texto. Un carácter invisible solo vale donde una escritura o un emoji lo usa: uno que une o que elige la forma, detrás de su letra |
| `license` | Solo `CC-BY-4.0` |
| Colores | `#rrggbb` |
| `eye` | La mitad del ancho y del alto de un ojo: de 8 a 40 y de 8 a 50. Con 19 y 27 mide lo mismo que en los personajes de ymd |
| `points` | Los de la tabla, y cada uno es optativo. Son píxeles de la hoja entera, y valen con decimales |

| Punto | Sin él | Pieza | Hasta dónde puede ir |
|---|---|---|---|
| `eyes` | `[302,390] [374,390]` | `head` | Su casilla |
| `mouth` | `[338,452]` | `head` | Su casilla |
| `neck` | `[900,169]` | `torso` | Su casilla |
| `shoulderL`, `shoulderR` | `[797,193]` `[999,193]` | `torso` | Su casilla, y `L` a la izquierda de `R` |
| `hipL`, `hipR` | `[836,517]` `[954,517]` | `torso` | Su casilla, y `L` a la izquierda de `R` |
| `elbow` | `[200,905]` | `armR` | De 105 a 245 por debajo del hombro, y a 60 como mucho hacia un lado |
| `floor` | `[1352,455]` | `legR` | De 219 a 511 por debajo de la cadera. Solo cuenta su altura |
| `mic` | `[1042,915]` | `foreR` | De 166 a 388 del codo, y como mucho 160 más que del hombro al codo: con un antebrazo más largo, el micrófono no llegaría a la boca |

Esos límites van del 60 al 140 % de lo que miden los personajes que vienen con ymd.

## `character`

```
ymd-karaoke character --protocol 1 --in carpeta --out carpeta
```

| Argumento | Qué es |
|---|---|
| `--in` | La carpeta de quien dibuja. Solo se leen `character.json` y `sheet.png` |
| `--out` | Otra carpeta que ya existe y donde no están los tres archivos |

Dice `ready` y `done`. Los archivos no son válidos hasta `done`: si no llega a decirlo, ymd borra la carpeta.

| Archivo | Qué es |
|---|---|
| `sheet.png` | Las piezas a la mitad de tamaño, recortadas y juntas, en 1024×1024 como mucho. Pesa menos de 1 MB: si con todos sus colores pesa más, se queda con 256 |
| `small.png` | `sheet.png` a la mitad, con las piezas en el mismo orden y 64 colores. Unos 13 KB |
| `character.json` | Los datos con la forma de `Character`, de `characters.ts` de ymd, más `author` y `license` |

**`small.png` se dibuja con los mismos datos.** Todo está en píxeles de `sheet.png`, así que `x`, `y`, `w` y `h` de cada pieza, que son pares, se multiplican por 0.5. En ymd eso es `scale: 0.5` en su `Sheet`.

Los dos dibujos se escriben desde los píxeles: solo llevan la cabecera, la paleta si tienen, el dibujo y el final. Lo que tiene menos del 3 % de opacidad (8 de 255) cuenta como vacío y se quita: los pinceles suaves y las gomas lo dejan lejos del dibujo, y en el escenario no se ve.

### Qué PNG se admite

- De 4 MB como mucho (4 194 304 bytes), y `character.json`, de 8 KB (8192).
- De 2048×1280 justos, con 8 bits por color y transparencia: RGBA, gris con transparencia, o bien RGB, gris o paleta si dicen qué color es transparente (`tRNS`). Entrelazado también. Los colores se leen como sRGB.
- Sin animación, sin partes obligatorias que no se conozcan y sin nada después del final. El texto, los perfiles de color, los datos EXIF y las demás partes optativas se admiten, pero ni se abren ni pasan.

El tamaño, la cabecera y las partes se miran antes de abrir el dibujo, y un dibujo que ocupa más de lo que dice se rechaza en cuanto se pasa. El peor de los que valen tarda alrededor de 1 s y usa unos 33 MB.

### Lo que puede estar mal

```json
{"type":"error","kind":"character","why":"edge","piece":"head","detail":"a piece is cut by the border of its cell"}
```

Dice solo lo primero que encuentra: mira los archivos, luego los datos y al final el dibujo, casilla por casilla. `piece` solo está cuando el fallo es de una pieza.

| `why` | Qué pasa |
|---|---|
| `missing` | Falta `character.json` o `sheet.png`, es un enlace o no se puede leer |
| `size` | Uno de los dos pesa demasiado, o la hoja no mide 2048×1280 |
| `data` | `character.json` no se entiende o trae algo que no se admite |
| `text` | Falta el nombre o el autor, es muy largo o lleva algo que no es texto |
| `point` | Un punto está fuera de su casilla o deja un cuerpo imposible. Trae `piece` |
| `format` | `sheet.png` no es un PNG de los que se admiten |
| `empty` | Una casilla obligatoria no tiene nada pintado. Trae `piece` |
| `edge` | Lo pintado toca el borde de su casilla, así que saldría cortado. Trae `piece` |
| `outside` | Hay algo pintado donde no hay casilla |

## `stage-template`

```
ymd-karaoke stage-template --protocol 1 --out carpeta
```

Como `template`, pero para un escenario. Deja `sheet.png`, de 2560×1600 y transparente, `guide.png`, con las casillas y un ejemplo en gris, y `stage.json`, con el nombre y el autor vacíos.

### La hoja del escenario

| Pieza | Casilla (x, y, ancho, alto) | La pintura llega a | Qué es |
|---|---|---|---|
| `sky` | 0, 0, 1600, 900 | Toda la casilla | El fondo |
| `curtain` | 1600, 0, 720, 900 | Toda la casilla | La mitad izquierda del telón. Su borde derecho es el centro |
| `side` | 0, 900, 160, 700 | Izquierda y abajo | La columna de la izquierda |
| `valance` | 1200, 1300, 400, 300 | Izquierda, arriba y derecha | La cenefa. Se repite: el final sigue en el principio |
| `floor` | 1600, 1300, 400, 300 | Izquierda, abajo y derecha | El suelo. Se repite |
| `bloom` | 160, 900, 1040, 700 | Izquierda y abajo | La mitad izquierda de lo que sube cuando florece |
| `branch` | 1200, 900, 800, 400 | Ningún borde | La rama que entra por la izquierda |
| `lampA` | 2320, 0, 240, 450 | Ningún borde | Un farol. Cuelga del centro de su borde de arriba |
| `lampB` | 2320, 450, 240, 450 | Ningún borde | El otro |
| `petalA` | 2000, 900, 280, 350 | Ningún borde | Lo que cae cuando florece |
| `petalB` | 2280, 900, 280, 350 | Ningún borde | Lo otro que cae |

Las once son obligatorias. En 2000, 1250, 560, 350 no se pinta nada.

- **Llegar a un borde** es tener pintura en alguno de sus últimos 4 píxeles. `side` y `bloom` pueden llegar también a los otros dos, `valance` al de abajo y `floor` al de arriba.
- Las que no llegan a ningún borde no pueden tener pintura en esos 4 píxeles de ninguno.
- `sky` y `curtain` no dejan ver nada detrás: todos sus píxeles tienen un 98 % de opacidad (250 de 255) o más. Salen opacos del todo.

### `stage.json` de quien dibuja

```json
{ "version": 1, "name": "Arrecife", "author": "Ana", "license": "CC-BY-4.0" }
```

Todo es obligatorio, y un campo que no está aquí se rechaza. Cada uno admite lo mismo que en `character.json`.

## `stage`

```
ymd-karaoke stage --protocol 1 --in carpeta --out carpeta
```

Los argumentos y el final son los de `character`. De la carpeta de quien dibuja solo se leen `stage.json` y `sheet.png`.

| Archivo | Qué es |
|---|---|
| `sheet.png` | Las once piezas juntas, en 2048×2048 como mucho, con 256 colores y 1 000 000 bytes como mucho. Unos 420 KB |
| `small.png` | `sheet.png` justo a la mitad, con 128 colores y 100 000 bytes como mucho. Unos 80 KB |
| `stage.json` | Lo que dice quien dibuja y dónde está cada pieza en `sheet.png` |

Si con esos colores pesa más, lleva menos. Hasta una hoja llena de ruido cabe.

```json
{
  "name": "Arrecife", "author": "Ana", "license": "CC-BY-4.0",
  "pieces": {
    "sky": { "x": 0, "y": 0, "w": 1060, "h": 596 },
    "curtain": { "x": 1062, "y": 0, "w": 432, "h": 540 }
  }
}
```

`pieces` trae siempre las once, en el orden de la tabla. Toda medida es par, también las de la hoja, así que en `small.png` todo está a la mitad exacta.

| Pieza | Cuánto mide en `sheet.png` |
|---|---|
| `sky` | 1060×596 |
| `curtain` | 432×540 |
| `side` | 80×350, toda su casilla |
| `bloom` | 520 de ancho. Por arriba, hasta donde hay pintura |
| `valance` | 200 de ancho. Por abajo, hasta donde hay pintura |
| `floor` | 200 de ancho. Por arriba, hasta donde hay pintura |
| Las demás | La mitad de lo pintado |

El PNG que se admite es el de `character`, con otras medidas: 2560×1600 justos y 8 MB como mucho (8 388 608 bytes). El peor tarda alrededor de 2 s y usa unos 50 MB.

Lo que puede estar mal se dice igual, con `"kind":"stage"`:

```json
{"type":"error","kind":"stage","why":"gap","piece":"sky","detail":"something of the cell is clear"}
```

`missing`, `size`, `data`, `text`, `format`, `empty`, `edge` y `outside` son los de `character`. No hay `point`, y hay uno nuevo:

| `why` | Qué pasa |
|---|---|
| `gap` | La pintura no llega a un borde al que tiene que llegar, o se ve algo detrás de `sky` o de `curtain`. Trae `piece` |

El programa no mira si el final de `valance` y de `floor` sigue en su principio.

## `art`

```
ymd-karaoke art --protocol 1 --out carpeta
```

Deja en la carpeta, que ya existe, los once dibujos que vienen con Karaoke. Son WebP, y juntos pesan 241 KB. Así quien no canta no los descarga con ymd.

| Archivos | Qué son |
|---|---|
| `theater-sky.webp`, `theater-drape.webp`, `theater-props.webp` | El teatro de papel: el fondo, medio telón y las demás piezas |
| `patio-sky.webp`, `patio-drape.webp`, `patio-props.webp` | El patio nocturno |
| `terrace-sky.webp`, `terrace-drape.webp`, `terrace-props.webp` | La terraza de piedra |
| `kiri.webp`, `amate.webp` | Los dos personajes |

Dónde está cada pieza lo sabe ymd. Si se cambia uno de estos dibujos, cambia la versión del programa, y ymd pide esa. Si alguno ya está en la carpeta, no escribe ninguno y responde `disk`.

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
| `character` | `character` no admite el personaje. Trae `why` y a veces `piece`: están en su apartado | Decir qué pieza es y cómo arreglarla |
| `stage` | `stage` no admite el escenario. Trae lo mismo | Lo mismo |
| `internal` | Un fallo del programa, o una orden o un argumento que no entiende | Reportarlo |

## Para probar sin sonido

Lo usan las pruebas de este repositorio y sirven para las de ymd:

| Argumento | Qué hace |
|---|---|
| `--output silent` | Una salida que no suena, con su propio reloj. También en `hear` |
| `--microphone-file voz.pcm` | Un archivo en vez del micrófono, con el formato de `prepare`. En `sing` va con la canción: en el segundo 10 se oye el segundo 10 del archivo. Un segundo después de acabarse, se comporta como un micrófono desconectado |

## Cambios

Agregar una palabra, un argumento, una orden, un campo, una línea o un `why` no cambia el número: ymd ignora lo que no conoce. Quitar o cambiar algo lo sube.
