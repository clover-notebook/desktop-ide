# Primeros pasos con los notebooks

Este notebook es un programa en C cortado en trozos pequeños, llamados **celdas**. Las ejecutas una a una y ves cada resultado justo debajo de su código. Entre ellas puede haber notas como esta. También puedes crear notebooks en C++.

Haz clic en la celda de abajo y pulsa **{cell}**, o haz clic en su botón ▶.

@

## 1. Una celda es el interior de main

Esa celda es exactamente lo mismo que este programa completo:

@

Clover Notebook escribe `main` e incluye `stdio.h` por ti. Todo lo que puedes escribir dentro de `main` funciona en una celda, como variables, condiciones y bucles:

@

Cambia el `7` y ejecuta la celda otra vez. Su resultado se reemplaza.

## 2. Las celdas comparten sus variables

Ejecuta estas dos celdas en orden. La segunda usa la variable de la primera.

@

@

Juntas equivalen a escribir una después de la otra en `main`:

@

Ahora ejecuta otra vez solo la segunda celda. Obtienes 7 manzanas, porque un notebook recuerda sus variables entre ejecuciones. El número entre corchetes junto a una celda indica cuándo se ejecutó: `[4]` fue la cuarta.

**Reiniciar**, arriba, olvida todas las variables para que puedas empezar de nuevo.

## 3. Las funciones van en una celda de Declaraciones

En C, una función no se puede escribir dentro de `main`, así que tampoco puede estar en una celda normal. Pon las funciones, los tipos y las macros en una celda de **Declaraciones**. Es la parte del archivo que está encima de `main`.

@

Ejecútala una vez. No muestra nada, pero las celdas siguientes ya pueden usar `Book` y `pages_left`:

@

Como un solo programa:

@

Para añadir una celda propia, usa **Código**, **Markdown** y **Declaraciones** arriba, o coloca el puntero entre dos celdas.

## 4. Incluye lo que necesites

Escribe un `#include` en la celda que lo necesita. Clover Notebook lo mueve al principio del programa. La biblioteca estándar está lista para usar. Las demás, como raylib, se instalan con un botón en el panel **Bibliotecas**.

@

## 5. Pide datos

`scanf` funciona como en cualquier programa en C. Ejecuta la celda, escribe tu respuesta debajo y pulsa **Intro**.

@

## 6. Equivocarse no es peligroso

Quita un punto y coma en cualquier celda de arriba y ejecútala. Clover Notebook muestra el error en su línea y tus variables conservan sus valores. Corrige la línea y ejecuta la celda otra vez.

## 7. Un notebook completo

Así encaja todo: un pequeño informe sobre una semana de temperaturas. Primero las funciones:

@

Después los datos, en una celda propia para que sea fácil cambiarlos:

@

Ahora cada pregunta tiene su propia celda:

@

@

Un resultado no tiene por qué ser texto. Con `plot.h` de Clover Notebook, los mismos números se convierten en una gráfica:

@

Cambia una temperatura, ejecuta otra vez la celda de los datos y luego las celdas de debajo.

## Qué hacer después

- **{run}** ejecuta todo el notebook desde el principio. Hazlo antes de compartirlo, para comprobar que funciona al empezar de cero.
- Este notebook está en modo **Libre**: ejecuta cualquier celda, en cualquier orden. En el modo **De arriba abajo**, cada ejecución vuelve a empezar desde la primera celda. Elige el modo arriba a la derecha.
- Cuando tu código crezca y ocupe varios archivos, usa archivos `.c` y `.h` normales. Un notebook también puede incluir tus cabeceras. **Guardar como archivo fuente**, en el menú Notebook, convierte un notebook en uno de ellos.
- **Exportar como página web** y **Imprimir o guardar como PDF**, en el menú Archivo, sirven para compartirlo.

Este notebook es tuyo, así que cambia lo que quieras y guárdalo con **{save}** para conservarlo. La página de inicio y el menú Ayuda siempre abren una copia nueva.
