# Erste Schritte mit Notebooks

Dieses Notebook ist ein C-Programm, das in kleine Teile geschnitten ist, die **Zellen**. Sie führen sie einzeln aus und sehen jedes Ergebnis direkt unter dem Code. Dazwischen können Notizen wie diese stehen. Notebooks gibt es auch in C++.

Klicken Sie auf die Zelle unten und drücken Sie **{cell}** oder klicken Sie auf ihre Schaltfläche ▶.

@

## 1. Eine Zelle ist das Innere von main

Diese Zelle ist genau dasselbe wie dieses vollständige Programm:

@

Clover Notebook schreibt `main` und bindet `stdio.h` für Sie ein. Alles, was Sie in `main` schreiben können, funktioniert auch in einer Zelle, zum Beispiel Variablen, Bedingungen und Schleifen:

@

Ändern Sie die `7` und führen Sie die Zelle noch einmal aus. Ihr Ergebnis wird ersetzt.

## 2. Zellen teilen sich ihre Variablen

Führen Sie diese beiden Zellen nacheinander aus. Die zweite verwendet die Variable der ersten.

@

@

Zusammen sind sie dasselbe, als stünden sie in `main` hintereinander:

@

Führen Sie jetzt nur die zweite Zelle noch einmal aus. Sie erhalten 7 Äpfel, weil sich ein Notebook seine Variablen zwischen den Ausführungen merkt. Die Zahl in Klammern neben einer Zelle zeigt, wann sie ausgeführt wurde: `[4]` war die vierte.

**Neu starten** oben vergisst alle Variablen, sodass Sie von vorn beginnen können.

## 3. Funktionen gehören in eine Zelle für Deklarationen

In C kann eine Funktion nicht innerhalb von `main` stehen, also auch nicht in einer normalen Zelle. Schreiben Sie Funktionen, Typen und Makros in eine Zelle für **Deklarationen**. Sie ist der Teil der Datei über `main`.

@

Führen Sie sie einmal aus. Sie gibt nichts aus, aber die Zellen danach können jetzt `Book` und `pages_left` verwenden:

@

Als ein Programm:

@

Um eine eigene Zelle hinzuzufügen, verwenden Sie oben **Code**, **Markdown** und **Deklarationen**, oder zeigen Sie zwischen zwei Zellen.

## 4. Einbinden, was Sie brauchen

Schreiben Sie ein `#include` in die Zelle, die es braucht. Clover Notebook verschiebt es an den Anfang des Programms. Die Standardbibliothek ist sofort verfügbar. Andere, zum Beispiel raylib, kommen mit einer Schaltfläche im Bereich **Bibliotheken**.

@

## 5. Nach einer Eingabe fragen

`scanf` funktioniert wie in jedem C-Programm. Führen Sie die Zelle aus, geben Sie Ihre Antwort darunter ein und drücken Sie **Eingabe**.

@

## 6. Fehler sind ungefährlich

Entfernen Sie in einer Zelle oben ein Semikolon und führen Sie sie aus. Clover Notebook zeigt den Fehler in seiner Zeile an, und Ihre Variablen behalten ihre Werte. Korrigieren Sie die Zeile und führen Sie die Zelle noch einmal aus.

## 7. Ein vollständiges Notebook

So passt alles zusammen: ein kleiner Bericht über die Temperaturen einer Woche. Zuerst die Funktionen:

@

Dann die Daten, in einer eigenen Zelle, damit sie leicht zu ändern sind:

@

Jetzt bekommt jede Frage ihre eigene Zelle:

@

@

Ein Ergebnis muss kein Text sein. Mit `plot.h` von Clover Notebook werden dieselben Zahlen zu einem Diagramm:

@

Ändern Sie eine Temperatur, führen Sie die Zelle mit den Daten noch einmal aus und dann die Zellen darunter.

## Wie es weitergeht

- **{run}** führt das ganze Notebook von oben aus. Tun Sie das, bevor Sie es weitergeben, um zu prüfen, dass es bei einem Neuanfang funktioniert.
- Dieses Notebook ist im Modus **Frei**: Führen Sie jede Zelle in beliebiger Reihenfolge aus. Im Modus **Von oben nach unten** beginnt jede Ausführung wieder bei der ersten Zelle. Den Modus wählen Sie oben rechts.
- Wenn Ihr Code auf mehrere Dateien anwächst, verwenden Sie normale `.c`- und `.h`-Dateien. Ein Notebook kann auch Ihre Header einbinden. **Als Quelldatei speichern** im Menü „Notebook“ macht aus einem Notebook eine solche Datei.
- **Als Webseite exportieren** und **Drucken oder als PDF speichern** im Menü „Datei“ sind zum Weitergeben da.

Dieses Notebook gehört Ihnen, ändern Sie also, was Sie möchten, und speichern Sie es mit **{save}**, um es zu behalten. Die Startseite und das Menü „Hilfe“ öffnen immer eine frische Kopie.
