# AllroundFileViewer

Schneller Datei-Viewer für Windows: Bilder, PDF, SVG, JPEG XL, Text und Quellcode, Markdown, ZIP/CBZ, 3D-Modelle (STL, 3MF, OBJ), CAD-Zeichnungen (DWG, DXF) und CAD-Modelle (STEP, IFC), dazu Office-Dokumente und E-Mails über die Windows-Vorschau sowie Outlook-winmail.dat mit Anhängen. GPU-beschleunigt, ohne WebView.
*Fast file viewer for Windows: images, PDF, SVG, JPEG XL, text and source code, Markdown, ZIP/CBZ, 3D models (STL, 3MF, OBJ), CAD drawings (DWG, DXF) and CAD models (STEP, IFC), plus Office documents and e-mails through the Windows preview. GPU-accelerated, no WebView.*

> Arbeitsname. Status: Meilenstein 6 (Release-Pipeline, Auto-Update, Handbuch) in Arbeit. / Working title. Status: milestone 6 (release pipeline, auto-update, manual) in progress.
>
> Handbuch: [docs/HANDBUCH.md](docs/HANDBUCH.md).

## Installation

`AllroundFileViewer-<Version>-setup.exe` starten und „Installieren“ wählen (oder `allroundfileviewer.exe` aus der ZIP ohne Datei starten und „Installieren (für diesen Benutzer)“ wählen); Administratorrechte sind nicht nötig. Danach macht „Als Standard-App festlegen …“ AllroundFileViewer zur Standard-App für einen Dateityp. Deinstallieren über Einstellungen → Apps → Installierte Apps.
*Run `AllroundFileViewer-<version>-setup.exe` and choose “Install” (or start `allroundfileviewer.exe` from the ZIP without a file and choose “Install (for this user)”); no administrator rights needed. “Set as default app…” then makes AllroundFileViewer the default app for a file type. Uninstall via Settings → Apps → Installed apps.*

Strg+D macht den Viewer zur Standard-App für den Typ der angezeigten Datei: direkt, wenn dafür noch nichts gewählt ist, sonst über die Auswahl von Windows („Immer“). Rechtsklick auf eine Datei → „AllroundFileViewer“ öffnet sie auch ohne Zuordnung. Zugeordnete Typen bekommen ein eigenes Symbol mit der Endung in der Farbe ihrer Gruppe; Fotos und Videos behalten im Explorer ihre Miniaturansicht.
*Ctrl+D makes the viewer the default app for the type of the file shown: directly if nothing has been chosen yet, otherwise through the Windows dialog (“Always”). Associated types get their own icon with the extension in the color of their group; photos and videos keep their thumbnails in File Explorer.*

## Bedienung / Controls

| Taste / Key | Funktion | Function |
|---|---|---|
| Bild ↓ / Bild ↑, Leertaste, Umschalt+Leertaste | in der Datei blättern | page within the file |
| Leertaste bei Video und Audio | Pause / weiter; am Ende nächste Datei | pause / resume; at the end, next file |
| 1, 2, 3, 4, 6, 8, 9 | Rasteransicht: so viele Seiten bzw. Dateien gleichzeitig (1 = eine); 4 × 4 im Kontextmenü unter „Rasteransicht“ | multi view: that many pages or files at once (1 = single); 4 × 4 in the context menu under "Rasteransicht" (grid view) |
| → / ←, Leertaste am Ende, Wischen links/rechts | nächste / vorige Datei | next / previous file |
| Strg+Rad, Spreizgeste, + / − | Zoom | zoom |
| Strg+0 / Strg+1 / Strg+2 | Einpassen / 100 % / Breite | fit / 100% / fit width |
| F11 | Vollbild | full screen |
| Strg+L | zur letzten Position der vorigen Sitzung | jump to the last position of the previous session |
| Enter, Doppelklick | im Standardprogramm öffnen (ist AllroundFileViewer der Standard: im vorigen Programm) | open in the default app (if AllroundFileViewer is the default: in the previous app) |
| Umschalt+Enter | „Öffnen mit“ | "Open with" |
| Strg+N | neues Fenster | new window |
| Alt+Enter | Eigenschaften der Datei | file properties |
| E | im Explorer anzeigen (Datei markiert) | show in File Explorer (file selected) |
| Rechtsklick | Kontextmenü | context menu |
| R / L | rechts / links drehen | rotate right / left |
| B | Datei umbenennen | rename the file |
| Entf | in den Papierkorb | move to the Recycle Bin |
| Alt+1–9 / Umschalt+1–9 | in Zielordner verschieben / Zielordner festlegen | move to target folder / set target folder |
| Strg+D | als Standard für diesen Dateityp festlegen | set as default for this file type |
| F1 | Hilfe (Tasten, Maus, Über) | help (keys, mouse, about) |
| I | Dateiinformationen (alle Angaben, änderbar) | file information (all properties, editable) |
| N | Navigationszeile ein/aus | show/hide the navigation bar |
| F | Filmstreifen | filmstrip |
| Ziehen, Doppel-/Dreifachklick, Strg+A | Text markieren bzw. Rahmen aufziehen | select text or draw a rectangle |
| Strg+C | Markierung, sonst Bild bzw. Seite kopieren | copy selection, else image or page |
| Strg+Umschalt+C | Dateipfad kopieren | copy file path |
| Strg+Umschalt+T | Text erkennen und kopieren | recognize and copy text |
| Strg+F, F3 | im PDF suchen, nächster Treffer | find in PDF, next match |
| Strg+S, Rücktaste | winmail.dat: alle Anhänge speichern; vom Anhang zurück zur Nachricht | winmail.dat: save all attachments; back from an attachment to the message |
| Strg+O, Datei ins Fenster ziehen | Datei öffnen | open a file |
| Strg+U | nach Updates suchen bzw. geladenes gleich installieren | check for updates or install the downloaded one now |
| Strg+V | Datei, Bild oder Text aus der Zwischenablage | file, image or text from the clipboard |
| Alt+Ziehen, rechte Maustaste ziehen, Titelleistensymbol ziehen | Datei hinausziehen (Explorer, Mail, Upload-Feld) | drag the file out (Explorer, mail, upload field) |
| 3D: Ziehen, Rad, ↑/↓, Umschalt+←/→, Pos1 | drehen, zoomen, Ansicht zurücksetzen | rotate, zoom, reset view |
| Mittlere Maustaste ziehen | verschieben | pan |
| Esc | Markierung aufheben, sonst beenden (in der Rasteransicht: zurück zu einer Seite) | clear selection, else quit (in multi view: back to single view) |

## Bauen / Build

```powershell
.\tools\build.ps1
```

Benötigt Rust (stable, MSVC). Das Skript lädt PDFium (geprüft per SHA256) und legt `dist\` an.
*Requires Rust (stable, MSVC). The script downloads PDFium (SHA256-verified) and creates `dist\`.*

## Lizenz / License

MIT, siehe [LICENSE](LICENSE). Komponenten Dritter: [docs/THIRD-PARTY.md](docs/THIRD-PARTY.md).
