# AllroundFileViewer – Handbuch (Entwurf)

> Entwurf. AllroundFileViewer steht für den Produktnamen, der noch festgelegt wird (im Programm: `afv_core::PRODUCT_NAME`);
> allroundfileviewer steht für den Dateinamen in Kleinbuchstaben (`product_file!`). Beim Namensentscheid beide Platzhalter
> ersetzen. Das Logo ist endgültig (`assets/logo.svg`), Bildschirmfotos folgen.

AllroundFileViewer zeigt Dateien sofort an: Fotos, PDFs, Text, Office-Dokumente, 3D-Modelle, Videos und Musik, ohne
das jeweilige Programm zu öffnen. Es startet in Sekundenbruchteilen, blättert flüssig durch ganze Ordner und
verändert Dateien nur, wenn Du es willst.

## 1. Installieren

1. **AllroundFileViewer-<Version>-setup.exe** von der Website starten und **Installieren** wählen. Installiert wird nur
   für Deinen Windows-Benutzer, Administratorrechte sind nicht nötig. Zum Schluss startet „AllroundFileViewer jetzt
   starten“ das Programm. Ohne Fenster (Verteilung per Skript): `AllroundFileViewer-<Version>-setup.exe /S`.
2. Alternativ Windows Portable (ZIP) entpacken, allroundfileviewer.exe ohne Datei starten und im Startfenster
   **Installieren (für diesen Benutzer)** wählen.
3. **Als Standard-App für .jpg festlegen …** im Startfenster (mit der Endung der zuletzt geöffneten Datei) oder
   **Strg+D** bei einer geöffneten Datei: Hast Du für den Dateityp noch kein Programm gewählt, ist AllroundFileViewer
   sofort der Standard, ohne weiteres Fenster. Sonst öffnet sich die Auswahl von Windows: **AllroundFileViewer** wählen,
   dann **Immer** (Windows 10: Haken bei „Immer“ setzen, dann **OK**). AllroundFileViewer meldet „Geschafft“, sobald die
   Zuordnung steht. Das geht auch bei Endungen, die Windows nicht kennt, aber nicht bei Programmdateien wie .exe.
   Beim Deinstallieren gilt für direkt eingetragene Dateitypen wieder der vorherige Wert.
   Ohne Standard geht es auch per Rechtsklick auf die Datei → **AllroundFileViewer**.

Zugeordnete Dateitypen zeigen im Explorer ein eigenes Symbol: die Endung („PDF“, „DOCX“) auf einem Blatt in
der Farbe ihrer Gruppe (Fotos, PDF, Text, Office, Video, Audio …). Fotos und Videos behalten ihre
Miniaturansicht; das Symbol erscheint bei ihnen nur in kleinen Ansichten.

AllroundFileViewer liegt danach unter `%LOCALAPPDATA%\Programs\AllroundFileViewer` und steht im Startmenü und unter
*Einstellungen → Apps → Installierte Apps*.

**Deinstallieren:** *Einstellungen → Apps → Installierte Apps → AllroundFileViewer → Deinstallieren*. Dabei
verschwinden auch alle Einträge in der Registrierung und die gespeicherten Positionen.

## 2. Dateien öffnen

- Im Explorer doppelklicken (wenn AllroundFileViewer die Standard-App ist) oder *Öffnen mit → AllroundFileViewer*.
- Rechtsklick auf eine Datei → **AllroundFileViewer** (Windows 11: im klassischen Menü, *Weitere Optionen anzeigen* oder Umschalt+F10).
- Datei ins Fenster ziehen.
- **Strg+O** oder im Startfenster **Datei öffnen …**.
- **Strg+V** oder im Startfenster **Aus der Zwischenablage**: kopierte Dateien, Bilder (z. B. ein Ausschnitt aus dem
  Snipping Tool) und Text. Bilder und Text landen dafür in einem Temp-Ordner, der beim Beenden gelöscht wird.

Läuft AllroundFileViewer schon, übernimmt das oberste Fenster eine geöffnete Datei. Ohne Datei gestartet, öffnet sich ein
weiteres Fenster mit dem Startfenster; ebenso mit **Strg+N** (*Neues Fenster* im Menü). Das Startfenster zeigt das
Logo groß im Hintergrund und darüber die Knöpfe; **Zuletzt: <Datei>** (oder Strg+L) öffnet die zuletzt angesehene
Datei an derselben Stelle. Im Startfenster reicht das Logo bis an den oberen Fensterrand.

**Statuszeile:** Unten zeigt eine Zeile Hinweise und Fehler, sonst Seite und Zoom. Links blättern ‹ › zur vorigen
bzw. nächsten Datei, daneben steht die Position im Ordner („12 / 348“); rechts zoomen **−** und **+**, **Hilfe** (F1)
und **Menü** öffnen Hilfe und Kontextmenü. **N** blendet die Zeile aus und wieder ein. Im Vollbild und ausgeblendet
erscheint sie, wenn die Maus an den unteren Rand kommt oder eine Meldung eintrifft.

**Sprache:** Die Oberfläche ist deutsch auf einem deutschen Windows, sonst englisch. *Menü → Einstellungen → Sprache
(Language)* legt Deutsch oder English fest, unabhängig von Windows.

**Hell oder dunkel:** Voreingestellt ist Dunkel. *Menü → Einstellungen → Darstellung* bietet Hell, Dunkel und System
(wie Windows).

**Hilfe (F1):** eine eigene Seite im Fenster mit den Tabs **Tasten**, **Maus** und **Über** (Version, Updates,
Lizenz, Impressum und Datenschutz). F1, Esc oder ✕ schließen sie; das Dokument darunter bleibt geladen.

**Datei weitergeben:** Das Symbol links in der Titelleiste ziehen (wie in der Vorschau am Mac) oder mit gedrückter
Alt-Taste ins Bild klicken und ziehen; ebenso mit der rechten Maustaste ins Bild klicken und ziehen. So landet die angezeigte Datei im Explorer, in einer E-Mail oder im
Upload-Feld einer Webseite („Dateien hierher ziehen“).

## 3. Blättern und Zoomen

| Taste | Funktion |
|---|---|
| → / ←, Wischen nach links/rechts | nächste / vorige Datei im Ordner (Reihenfolge wie im Explorer-Fenster) |
| Bild ↓ / Bild ↑, Leertaste, Umschalt+Leertaste | in der Datei blättern; am Ende weiter zur nächsten Datei |
| 1, 2, 3, 4, 6, 8, 9 | Rasteransicht, 1 zurück zu einer Seite (siehe unten); 4 × 4 im Kontextmenü |
| Strg+Mausrad, Spreizgeste, + / − | Zoom |
| Strg+0 / Strg+1 / Strg+2 | Einpassen / 100 % / Breite |
| Pos1 / Ende | Anfang / Ende der Datei |
| F11 | Vollbild |
| Strg+L | zurück zur letzten Stelle der vorigen Sitzung |
| Esc | Aus einem angeklickten Office-Dokument zurück zum Viewer; Markierung aufheben; in der Rasteransicht zurück zu einer Seite; sonst zeigt das erste Esc einen Hinweis und ein zweites beendet (die Stelle wird gespeichert) |
| Ziehen mit der mittleren Maustaste | verschieben (immer); ein vergrößertes Foto auch durch Ziehen |

Die zwei vorigen und die zwei nächsten Dateien werden im Hintergrund vorgeladen (außer Dateien über 64 MB), damit
das Blättern sofort geht; PDFs erscheinen erst grob, gleich danach scharf. Kleine Bilder werden auf die
Fenstergröße vergrößert, große eingepasst.

**Rasteransicht:** Die Tasten 2, 3, 4, 6, 8 und 9 zeigen so viele Seiten gleichzeitig (2 und 3 nebeneinander,
4 = 2 × 2, 6 = 3 × 2, 8 = 4 × 2, 9 = 3 × 3). Im Kontextmenü stehen sie unter **Rasteransicht** als Zeilen × Spalten
(1, 1 × 2, 1 × 3, 2 × 2, 2 × 3, 3 × 3), dazu 4 × 4 mit 16 Seiten; die aktive Ansicht ist abgehakt. Bei mehrseitigen Dokumenten sind es die Seiten der Datei, bei Fotos
und einseitigen Dokumenten die nächsten Dateien vom gleichen Typ, jeweils mit Namen. Leertaste, Bild ↓ / ↑,
Cursortasten und Mausrad blättern um eine ganze Ansicht. Die Kachel unter dem Mauszeiger ist umrandet; ein Klick zeigt
die Seite bzw. Datei einzeln, ein Doppelklick öffnet sie im Standardprogramm. Die Taste der Rasteransicht führt ab der
aktuellen Seite zurück ins Raster; **1** oder **Esc** kehrt zu einer Seite zurück.

**Video und Audio** spielen beim Öffnen sofort. Unten liegt eine Wiedergabeleiste: Abspielen/Anhalten, die
Position, ein Fortschrittsbalken und die Dauer. Ein Klick in den Balken springt an die Stelle, Ziehen spult; bei
Audio geht das auch in der Wellenform. Der Knopf rechts (**1×**) schaltet die Geschwindigkeit weiter: 0,5× bis 2×.
Die **Leertaste** hält an und spielt weiter; ist die Datei zu Ende, geht es mit der Leertaste zur nächsten Datei,
mit Umschalt+Leertaste zur vorigen.

## 4. Aussortieren und Weitergeben

| Taste | Funktion |
|---|---|
| Entf | löschen (in den Papierkorb) |
| Umschalt+1 … 9 | Zielordner für die Ziffer festlegen |
| Alt+1 … 9 | Datei in den Zielordner verschieben |
| Strg+D | AllroundFileViewer als Standard für diesen Dateityp festlegen (direkt oder mit der Auswahl von Windows) |
| F1 | Hilfe: Tasten, Maus, Über (Version, Updates, Lizenz, Hinweise, Impressum, Datenschutz) |
| Enter, Doppelklick | im Standardprogramm öffnen (z. B. zum Bearbeiten); ist AllroundFileViewer selbst der Standard, das Programm, das es vorher war |
| Umschalt+Enter | in anderer App öffnen (Windows-Auswahl „Öffnen mit“); im Menü unter *Öffnen in* stehen die passenden Programme von A bis Z, gleichnamige mit Version |
| Strg+N | neues Fenster |
| Alt+Enter | Eigenschaften der Datei (Windows-Dialog) |
| E | im Explorer anzeigen, die Datei ist markiert |
| B | Datei umbenennen |
| Q | Kalenderdatei: Termin als QR-Code |
| Rechtsklick, Menütaste, „Menü“ in der Statuszeile | Kontextmenü: Öffnen (Neues Fenster, Öffnen in), Ansicht (Rasteransicht, Zoom, Vollbild, Drehen), Datei, Standardviewer, Einstellungen (Dateiinformationen, Navigationszeile, Filmstreifen, Code gliedern, Sprache, Darstellung Hell/Dunkel/System), Hilfe |
| R / L | Ansicht rechts / links drehen (die Datei bleibt unverändert) |
| Strg+C | Markierung kopieren (Text bzw. Ausschnitt), ohne Markierung Bild bzw. Seite |
| Strg+Umschalt+C | Dateipfad kopieren (wie „Als Pfad kopieren“ im Explorer) |
| Strg+Umschalt+T | Text erkennen und kopieren: mit Rahmen nur den Text darin, sonst den ganzen Text des Bildes bzw. der Seite (wie der Textextraktor im Snipping Tool) |
| Strg+A | allen Text markieren; ohne Text die ganze Seite |
| Strg+V | Datei, Bild oder Text aus der Zwischenablage anzeigen |
| Alt+Ziehen, Ziehen mit der rechten Maustaste, Titelleistensymbol ziehen | angezeigte Datei hinausziehen (Explorer, Mail, Upload-Feld) |
| Strg+S | winmail.dat: alle Anhänge in einem Ordner speichern |
| Rücktaste | vom geöffneten Anhang zurück zur Nachricht |

**Markieren wie in der Vorschau am Mac:** In PDFs, Text, Quellcode, Markdown und ZIP-Inhaltslisten wird der
Mauszeiger über Text zum I-Balken. Ziehen markiert Text, auch über mehrere Seiten; ein Doppelklick markiert ein
Wort, ein Dreifachklick den Absatz, Umschalt+Klick erweitert die Markierung. In PDFs genügt es, in der Nähe des
Texts zu beginnen. Weiter weg vom Text und in Bildern, SVG, CAD-Zeichnungen und Bildern im ZIP zieht man einen
Rahmen auf (bei Rasterbildern mit der Größe in Pixeln); mit gedrückter Strg-Taste immer, auch über Text. Strg+C
kopiert den markierten Text bzw. den Ausschnitt in voller Auflösung.

**Text in Bildern (Texterkennung):** Steht die Maus über einem Foto, einem Bildschirmfoto oder einer gescannten
PDF-Seite, erkennt AllroundFileViewer den Text darin mit der Texterkennung von Windows (wie das Snipping Tool). Danach
markiert und kopiert man ihn wie gewohnt: Ziehen, Doppelklick, Strg+A, Strg+C. Die Erkennung läuft im Hintergrund
und erst, wenn die Maus über dem Bild steht; Öffnen und Blättern werden dadurch nicht langsamer. Erkannt werden die
Sprachen, die in Windows installiert sind. **Strg+Umschalt+T** (oder *Text erkennen und kopieren* im Menü) kopiert
sofort: Ist ein Rahmen gezogen, nur den Text darin, sonst den Text des ganzen Bildes bzw. der Seite; im zweiten Fall
erinnert ein Hinweis daran, dass ein Rahmen den Bereich eingrenzt. Der Hinweis lässt sich dort oder im Menü unter
*Einstellungen* abschalten. Ein vergrößertes Foto verschiebt man weiter durch
Ziehen, einen Rahmen zieht man dort mit Umschalt oder Strg. Ein Klick daneben oder Esc hebt die Markierung auf. Office-Dateien
und E-Mails zeigt der Vorschauhandler von Windows; ob man dort markieren kann, entscheidet dieser.

## 5. Was AllroundFileViewer anzeigt

| Art | Dateien | Hinweise |
|---|---|---|
| Bilder | JPEG, PNG, GIF, BMP, TIFF, WebP, ICO, HEIC, AVIF, RAW u. a. | alles, wofür Windows einen Codec hat; fehlt einer, führt ein Knopf zur Erweiterung im Microsoft Store. EXIF-Drehung wird beachtet. |
| JPEG XL | .jxl | eigener Decoder |
| PDF | .pdf | Suche mit Strg+F, nächster Treffer F3 |
| SVG | .svg, .svgz | bei jedem Zoom scharf, auch mit eingebetteten Bildern |
| Text und Quellcode | .txt, .log, .rs, .py, .json, .xml u. v. a. | Syntaxfarben, auch für Code in .txt, .log oder .cfg (JSON, XML, HTML, SQL, Skripte mit `#!`); JSON und gepresstes XML werden eingerückt, **G** schaltet das um |
| Markdown | .md | gestaltet dargestellt |
| Archive | .zip, .cbz | Bilder darin als Seiten (Comics), sonst die Liste der Einträge |
| Office und E-Mail | .docx, .xlsx, .pptx, .odt, .rtf, .eml, .msg, .vcf u. a. | über die Vorschau-Handler von Windows bzw. Office, wie im Vorschaufenster des Explorers; Esc führt aus dem angeklickten Dokument zurück |
| Kalender | .ics, .ical, .ifb | Termine und Aufgaben mit Zeit, Ort, Teilnehmern und Wiederholung; **In Kalender übernehmen** in der Statuszeile (oder Enter) gibt die Datei an das Kalenderprogramm, **QR-Code** (oder **Q**) zeigt den Termin zum Scannen, siehe unten |
| Andere Dateien | .cfg, .ini, .conf und alles ohne bekannte Endung | Text wird als Text gezeigt (auch UTF-16), Binärdaten als Hexansicht (die ersten 1 MB) |
| Outlook-Anhang winmail.dat | winmail.dat, .dat und andere Namen mit TNEF-Inhalt | Kopf, formatierter Text und Anhänge, siehe unten |
| 3D-Modelle | .stl, .3mf, .obj | mit der Maus drehen, siehe unten |
| CAD-Modelle | .stp, .step, .ifc | STEP-Bauteile und -Baugruppen, IFC-Gebäudemodelle mit Fenster- und Türöffnungen; Ansicht wie bei 3D-Modellen |
| CAD-Zeichnungen | .dwg, .dxf | Modellbereich gezeichnet, bei jedem Zoom scharf; Layerfarben, Linientypen, Blöcke, Bemaßungen, Texte, Voll- und Musterschraffuren, Rasterbilder (liegt die Bilddatei nicht vor, nur ihr Rahmen). Eingerichtete Layouts folgen als weitere Seiten. Lässt sich eine Zeichnung nicht lesen, erscheint ihr eingebettetes Vorschaubild. |
| CAD-Vorschaubilder | .skp, .f3d, .f3z, .dwf, .dwfx | das in der Datei eingebettete Vorschaubild; die Dateiinformationen zeigen dann „Vorschaubild“ |
| Video | .mp4, .mov, .mkv, .avi, .wmv, .webm u. a. | spielt sofort; Größe und Dauer in den Dateiinformationen |
| Audio | .mp3, .wav, .flac, .m4a, .ogg u. a. | spielt sofort, mit Wellenform und Abspielmarke; Dauer, Abtastrate |

**3D-Modelle:** Ziehen mit der Maus dreht, das Mausrad und + / − zoomen, ↑ / ↓ kippen, Umschalt+← / → drehen,
Pos1 oder 0 stellt die Ansicht zurück. Die Dateiinformationen nennen Dreiecke und Größe.

**Termin als QR-Code:** Bei einer Kalenderdatei zeigt **QR-Code** in der Statuszeile (oder **Q**) Titel, Zeit und Ort und
darunter den QR-Code zum Scannen mit der Kamera des Handys. Bei mehreren Terminen wählst Du mit ← und →. Der Code entsteht
auf Deinem PC. In einen QR-Code passt nur wenig: Titel, Zeit und Ort haben Vorrang, unter dem Code steht, was gekürzt wurde
oder fehlt, zum Beispiel Teilnehmer oder Erinnerungen. Bei Serien übernehmen manche Handys nur den ersten Termin. Aus sehr
großen Dateien liest AllroundFileViewer die ersten 5000 Termine und sagt das unter dem Code.

**STEP und IFC** liest das Hilfsprogramm afv-cad.exe im Programmordner, getrennt vom Viewer und mit Zeit- und
Speichergrenze. Lässt sich eine Datei nicht zerlegen (fehlerhaft, zu groß, nicht unterstützte Flächenart),
erscheint „nicht darstellbar“ mit dem Grund; der Viewer läuft weiter.

**winmail.dat:** Outlook verschickt Nachrichten manchmal als winmail.dat, die viele Mailprogramme nicht öffnen.
AllroundFileViewer zeigt Betreff, Absender, Empfänger, Datum und den Nachrichtentext mit Formatierung und Bildern im Text.
Die Anhänge stehen in einer Leiste darunter: Ein Klick auf den Namen öffnet den Anhang im passenden Viewer, ← / →
blättern zwischen den Anhängen, die **Rücktaste** (oder Alt+←) führt zur Nachricht zurück. **⤓** speichert einen
Anhang, **Alle speichern …** bzw. **Strg+S** legt alle in einem Ordner ab, vorhandene Dateien bleiben erhalten.
Steckt eine weitere Outlook-Nachricht als Anhang darin, öffnet sie sich ebenso. Skripte in der Nachricht laufen
nicht, und Bilder aus dem Internet werden nicht nachgeladen. Geöffnete Anhänge liegen nur vorübergehend im
Temp-Ordner und werden beim Beenden gelöscht. Erkannt wird die Datei am Inhalt, nicht am Namen: Andere .dat-Dateien
öffnet AllroundFileViewer nicht.

**I** blendet die Dateiinformationen ein: rechts neben dem Bild und so hoch wie es, bei mehrseitigen Dokumenten über
die ganze Höhe. Sie zeigen alle Angaben, die Windows unter „Details“ kennt, in Gruppen. Ein Klick auf die Überschrift
klappt eine Gruppe zu oder auf. Werte mit Stift lassen sich eingeben (Enter speichert, Esc bricht ab), Werte mit Pfeil
öffnen eine Auswahl, leere Felder füllst Du über **Hinzufügen …** oder **Auswählen …**, die Bewertung mit den Sternen:

| Wert | Änderung |
|---|---|
| Name | umbenennen, auch mit **B** (markiert ist der Name ohne Endung) |
| Ordner | Datei in einen anderen Ordner verschieben |
| Dateityp | Kopie in einem anderen Dateityp speichern (siehe *Umwandeln*) |
| Dateigröße | Ziel in KB oder MB: JPEG über die Qualität, sonst über eine kleinere Bildgröße |
| Größe | Breite und Höhe in px, cm, mm oder %; ein Klick auf die Einheit schaltet um, die Kette hält das Seitenverhältnis |
| Farbtiefe | Graustufen, Farbe, Farbe mit Transparenz |
| Auflösung | dpi oder px/cm; bei JPEG und PNG ohne Neuberechnung des Bildes |
| Attribute | schreibgeschützt, versteckt, Archiv umschalten |
| Erstellt | als TT.MM.JJJJ hh:mm |
| Titel, Bewertung, Markierungen, Autoren, Copyright, Kamera u. a. | in die Datei schreiben, die Bilddaten bleiben unverändert |

Vor Änderungen am Bild fragt AllroundFileViewer, ob das Original ersetzt oder eine Kopie daneben gespeichert wird.
Aufnahmedatum und andere EXIF-Angaben bleiben dabei erhalten.

Unten in der Leiste stehen **Öffnen in**, **Verschieben**, **Umwandeln**, **Im Explorer anzeigen**, **Dateipfad
kopieren** und **Löschen**. Steht die Maus auf einem Knopf oder Wert, erklärt ein Hinweis, was er tut; bei gesperrten
Knöpfen nennt er den Grund. Mit der Tastatur: TAB wechselt den Bereich, die Cursortasten, Pos1 und
Ende wählen, Enter löst aus.

**Umwandeln** speichert eine Kopie daneben, das Original bleibt:

| Datei | Ziele |
|---|---|
| Bild | JPEG, PNG, TIFF, BMP, GIF, JPEG XR (nicht bei Animationen und mehrseitigen TIFFs) |
| Markdown | HTML, Text |
| CSV, TSV | HTML, Markdown |
| HTML, RTF | Text |
| Text und Quellcode | HTML |
| PDF | Text; bei gescannten Seiten auf Wunsch mit Texterkennung |

**Änderungen von außen:** Speichert ein anderes Programm die angezeigte Datei, lädt AllroundFileViewer sie neu und bleibt
an derselben Stelle. Wird sie umbenannt, geht es unter dem neuen Namen weiter. Ist sie nicht mehr vorhanden, bleibt die
Anzeige stehen, und ein Balken weist darauf hin.

**F** blendet den Filmstreifen mit Vorschaubildern des Ordners ein.

Nach dem Kopieren und nach der Texterkennung blitzt das Bild kurz auf und ein leiser Ton bestätigt es.

## 6. Updates

Die installierte Fassung sieht höchstens einmal je Stunde nach, ob es eine neue Version gibt, und zwar erst, wenn nach
dem Start bzw. dem Öffnen einer Datei alles fertig geladen ist. Gibt es eine, lädt sie AllroundFileViewer im Hintergrund,
prüft die Signatur und meldet in der Statuszeile „Update … ist geladen“. Beim Beenden zeigt das Fenster
**Update bereit** die installierte und die neue Version und darunter die Neuerungen, gegliedert in Neu, Verbessert und
Behoben: **Jetzt installieren** (Enter) aktualisiert nach dem Schließen, **Später** (Esc) fragt beim nächsten
Beenden wieder. Ohne Wahl installiert AllroundFileViewer nach 60 Sekunden von selbst; ein Balken über den Knöpfen und
die Sekunden im Knopf zeigen den Countdown. Beim ersten Start nach einem Update zeigt **Update installiert**
einmal, was seit der vorherigen Version neu ist, auch übersprungene Versionen. **Strg+U** (oder *Nach Updates suchen* im Menü bzw. in der
Hilfe) sucht sofort bzw. installiert ein geladenes Update gleich und startet neu. Windows Portable sucht nicht
nach Updates.

| Befehl | Wirkung |
|---|---|
| `allroundfileviewer.exe --updates-aus` / `--updates-an` | Suche nach Updates aus- bzw. einschalten |
| `allroundfileviewer.exe --kanal-rc` | auch Vorabversionen (Release Candidates) anbieten |
| `allroundfileviewer.exe --kanal-stable` | nur stabile Versionen (Standard) |

Übertragen wird dabei nur die Anfrage nach der Datei `latest.json`.

## 7. Datenschutz und Daten

- AllroundFileViewer verändert Dateien nur, wenn Du es auslöst: Umbenennen, Verschieben, Löschen und Änderungen in den
  Dateiinformationen.
- Gespeichert werden nur die zuletzt angesehene Datei und die Stelle darin, unter `%LOCALAPPDATA%\AllroundFileViewer`;
  dort liegen auch die Dateisymbole.
- Einstellungen und Programmdaten stehen unter `HKEY_CURRENT_USER\Software\AllroundFileViewer`.
- Was AllroundFileViewer an unseren Server sendet, steht in der Hilfe (F1) unter „Über“ › „Impressum und Datenschutz“.

## 8. Hilfe bei Problemen

| Beobachtung | Abhilfe |
|---|---|
| „Benötigt … aus dem Microsoft Store“ | Der Knopf öffnet die passende kostenlose Erweiterung (HEIC, AVIF, RAW, VP9, Web Media). |
| Office-Datei zeigt „keine Vorschau“ | Es ist kein Vorschau-Handler installiert (z. B. ohne Microsoft Office); Enter öffnet die Datei im Standardprogramm. |
| Video oder Audio ohne Bild bzw. Wellenform | Codec fehlt; unter Windows N das „Media Feature Pack“ installieren. |
| winmail.dat zeigt nur Text ohne Formatierung | Windows fehlt die MHT-Vorschau (Microsoft Windows Mail Mime Preview Handler); der Inhalt ist vollständig, nur ohne Gestaltung. |
| Anhang öffnet sich nicht („zeigt AllroundFileViewer nicht an“) | Der Dateityp wird nicht angezeigt; ⤓ speichert ihn, dann im passenden Programm öffnen. |
| Hinweis „Um die Standard-Apps zu ändern, rufen Sie Einstellungen … auf“ | Kam bis 1.9.3 bei Strg+D; ab 1.9.4 öffnet Strg+D die Auswahl von Windows mit „Immer“. |
| Im Fenster „Öffnen mit“ fehlt „Immer“, in den Eigenschaften fehlt „Ändern …“ | Windows sperrt die Auswahl, wenn der Dateityp einem Programm wie dem klassischen Editor (`notepad.exe`) zugeordnet ist. Datei in AllroundFileViewer öffnen, Strg+D drücken und bestätigen (ab 1.9.4). |

## 9. Defekte Programmeinträge

Manche Programme tragen sich in Windows unvollständig ein oder hinterlassen beim Entfernen Reste. Im Fenster „Öffnen mit“
stehen dann leere oder unbrauchbare Einträge. Findet AllroundFileViewer solche Einträge für die geöffnete Datei, steht
ein Hinweis in der Statuszeile und unter *Öffnen in* der Punkt **Defekte Einträge bereinigen …**. Das Fenster nennt
Programm und Dateitypen. Entfernt werden nur die Verweise auf die defekten Einträge, Programme und Dateien bleiben.

Einträge für alle Benutzer kann nur ein Administrator bereinigen, Windows fragt dann nach. Ohne Administratorrechte
bereinigt AllroundFileViewer nur Deine eigenen Einträge.

Vorher werden die Einträge gesichert. **Rückgängig** steht gleich danach in der Statuszeile, später im Menü unter
*Einstellungen*. Die Sicherung der Einträge für alle Benutzer bleibt nach dem Deinstallieren in Windows.

Im selben Fenster kannst Du **Dateitypen mit AllroundFileViewer öffnen** ankreuzen und darunter einzelne Dateitypen
wählen. Hat ein Dateityp schon ein funktionierendes Standardprogramm, steht es dabei und er ist nicht vorgewählt.
Danach zeigt das Fenster je Dateityp, ob Windows ihn jetzt mit AllroundFileViewer öffnet. Hast Du für
einen Dateityp schon früher ein Programm gewählt, lässt Windows nur Dich selbst umstellen: **Einstellungen öffnen**
führt an die richtige Stelle, der Stand im Fenster aktualisiert sich von selbst. Die Verknüpfungen gelten nur für Dein
Benutzerkonto und bleiben, wenn Du die Bereinigung rückgängig machst. Windows kann dann beim nächsten Öffnen einmal
nachfragen, womit es die Datei öffnen soll.

## 10. Systemvoraussetzungen

Windows 10 oder 11 (64 Bit). Grafik mit Direct3D 11 (ohne passende Grafik zeichnet Windows in Software).
Office-Vorschau nur mit installierten Vorschau-Handlern.
