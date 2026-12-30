# Changelog

## [1.9.6] – 2026-12-30

### Deutsch
- Dateiinformationen: neue Symbolleiste mit Öffnen in, Verschieben, Umwandeln, Im Explorer anzeigen, Dateipfad kopieren und Löschen.
- Dateiinformationen: Die Größe änderst Du in px, cm, mm oder %. Die Kette hält das Seitenverhältnis. Dateigröße und Auflösung haben ebenfalls eine Einheit zum Umschalten.
- Dateiinformationen: alle Felder, die Windows unter „Details“ zeigt, in Gruppen zum Auf- und Zuklappen. Was sich ändern lässt, hat einen Stift, eine Auswahl oder Sterne. Bilddaten bleiben dabei unverändert.
- Umwandeln: Bilder, Text, Markdown, HTML, CSV, RTF und PDF in andere Dateitypen. Das Original bleibt. Bei gescannten PDFs erkennt AllroundFileViewer den Text auf Wunsch.
- Ändert ein anderes Programm die angezeigte Datei, lädt AllroundFileViewer sie neu und bleibt an derselben Stelle. Umbenennen und Löschen erkennt es auch.
- Kalenderdateien (ICS): Taste Q oder „QR-Code“ in der Statuszeile zeigt den Termin als QR-Code. So übernimmst Du ihn mit der Kamera des Handys in den Kalender. Der Code entsteht auf Deinem PC. Was nicht hineinpasst, steht darunter.
- Taste B: Datei umbenennen.
- Links drehen geht nur noch mit L, Umschalt+R entfällt.
- Kurze Erklärungen, wenn die Maus auf einem Knopf oder Wert steht, auch bei Bedienung mit der Tastatur. Bei gesperrten Knöpfen steht der Grund dabei.
- Dateiinformationen lassen sich ganz mit der Tastatur bedienen.
- „Öffnen in“ erkennt Programme, die in Windows fehlerhaft eingetragen sind, und entfernt die defekten Einträge auf Wunsch. Vorher werden die Einträge gesichert, Du kannst sie wiederherstellen. Auf Wunsch verknüpft AllroundFileViewer die betroffenen Dateitypen danach mit sich und zeigt, welche Windows jetzt damit öffnet.
- Das Startfenster zeigt auch bei kleinem Fenster alle Knöpfe.

### English
- File information: new toolbar with open in, move, convert, show in Explorer, copy file path and delete.
- File information: change the size in px, in, cm or %. The chain keeps the aspect ratio. File size and resolution also have a unit you can switch.
- File information: all fields Windows shows under “Details”, in groups you can collapse. What can be changed has a pencil, a list or stars. The image data stays unchanged.
- Convert: images, text, Markdown, HTML, CSV, RTF and PDF to other file types. The original is kept. For scanned PDFs, AllroundFileViewer recognizes the text if you want.
- When another program changes the file shown, AllroundFileViewer reloads it and stays at the same position. It also notices renaming and deleting.
- Calendar files (ICS): key Q or “QR code” in the status bar shows the event as a QR code, so you can add it to your calendar with your phone’s camera. The code is created on your PC. Anything that does not fit is listed below it.
- Key B: rename the file.
- Rotate left now only works with L, Shift+R is gone.
- Short explanations when the mouse rests on a button or value, also when using the keyboard. Locked buttons tell you why.
- File information can be used entirely with the keyboard.
- “Open in” detects apps that are not registered correctly in Windows and removes the broken entries if you want. The entries are backed up first, you can restore them. If you want, AllroundFileViewer then links the affected file types to itself and shows which ones Windows now opens with it.
- The start window shows all buttons, even when the window is small.

## [1.9.5] – 2026-12-29

### Deutsch
- Neuer Name: AllFileViewer heißt jetzt AllroundFileViewer. Das Update übernimmt Einstellungen, zugeordnete Dateitypen, letzte Position und Verknüpfungen auf Desktop und Taskleiste.
- PDF: Sichtbare Signaturen und andere Formularfelder werden angezeigt.
- Dunkel ist jetzt voreingestellt. Wer schon gewählt hat, behält seine Wahl. Zur Auswahl stehen Hell, Dunkel und System.
- Filmstreifen, Dateiinformationen und Navigationszeile sind beim nächsten Start so eingestellt wie zuletzt.
- Dateiinformationen: Bei mehrseitigen Dokumenten nutzt die Seitenleiste die volle Höhe. „Größe“ heißt „Dateigröße“, „Abmessungen“ heißt „Größe“.
- „Öffnen in“ zeigt alle passenden Programme und keine leeren Einträge mehr.
- Beim Umwandeln eines Bilds bleibt im Dateinamen nur ein Dateityp in der Klammer stehen.
- Lange Dateinamen werden in der Titelleiste und in Meldungen in der Mitte gekürzt, der Rest bleibt lesbar. Das Fenster hat eine Mindestgröße.
- Die Rückfrage beim Ändern eines Bilds ist auch auf einem deutschen Windows ganz in der Sprache der Oberfläche.

### English
- New name: AllFileViewer is now AllroundFileViewer. The update keeps your settings, file type associations, last position and shortcuts on the desktop and taskbar.
- PDF: visible signatures and other form fields are shown.
- Dark is now the default. If you have already chosen, your choice stays. You can pick Light, Dark or System.
- Filmstrip, file information and navigation bar start the way you left them.
- File information: for documents with several pages the sidebar uses the full height. “Size” is now “File size”, “Dimensions” is now “Size”.
- “Open in” lists all suitable programs and no more empty entries.
- When you convert an image, only one file type stays in brackets in the file name.
- Long file names are shortened in the middle in the title bar and in messages, so the rest stays readable. The window has a minimum size.
- The question before changing an image is entirely in the interface language, also on a Windows in another language.

## [1.9.4] – 2026-12-27

### Deutsch
- Als Standard festlegen (Strg+D): Hast Du für einen Dateityp noch nichts gewählt, ist AllFileViewer sofort der Standard. Sonst öffnet sich die Auswahl von Windows mit „Immer“, nicht mehr der Hinweis auf die Einstellungen. Das geht auch bei Endungen, die Windows nicht kennt. Beim Deinstallieren gilt wieder der vorherige Wert.
- Als Standard festlegen klappt auch, wenn Windows „Immer“ und „Ändern …“ nicht anbietet, etwa weil der klassische Editor gewählt ist: Strg+D nennt das bisherige Programm, löst die Zuordnung nach Deiner Bestätigung und trägt AllFileViewer ein.
- „Öffnen mit“ (Umschalt+Enter) zeigt dasselbe Fenster wie der Explorer, auch mit „Immer“. Dort steht „AllFileViewer“ statt „allfileviewer.exe“.
- Hilfe › Über: neuer Knopf „Hinweise“.
- Einstellungen: Sprache steht über Darstellung, „Wie Windows“ heißt „Wie System“.
- AllFileViewer und das Setup starten auch auf einem Windows, dem die Datei VCRUNTIME140.dll fehlt.
- Fehlt eine Datei, steht eine verständliche Meldung in der Sprache der Oberfläche da.
- Alt+F4 beendet das Programm auch bei offener Hilfe.
- Das Update-Fenster passt auch auf niedrige Bildschirme.
- Hilfe in schmalen Fenstern: Lange Beschreibungen werden umgebrochen statt abgeschnitten.

### English
- Set as default (Ctrl+D): if you have not chosen an app for a file type yet, AllFileViewer becomes the default right away. Otherwise the Windows dialog with “Always” opens instead of a pointer to Settings. This also works for extensions Windows does not know. Uninstalling restores the previous value.
- Set as default also works when Windows offers neither “Always” nor “Change…”, for example because the classic Notepad is chosen: Ctrl+D names the previous app, clears the association once you confirm and sets AllFileViewer.
- “Open with” (Shift+Enter) shows the same dialog as File Explorer, including “Always”. It lists “AllFileViewer” instead of “allfileviewer.exe”.
- Help › About: new “Notices” button.
- Settings: Language is listed above Appearance, “Same as Windows” is now “System default”.
- AllFileViewer and its setup also start on a Windows that lacks the file VCRUNTIME140.dll.
- If a file is missing, a clear message appears in the interface language.
- Alt+F4 closes the program while the help is open, too.
- The update window also fits on low screens.
- Help in narrow windows: long descriptions wrap instead of being cut off.

## [1.9.3] – 2026-12-27

### Deutsch
- Englische Oberfläche: Menü, Hilfe, Meldungen und Dateiinformationen gibt es auf Deutsch und Englisch. Die Sprache folgt Windows; Menü › Einstellungen › Sprache legt sie fest.
- Hell oder dunkel: Ohne eigene Wahl folgt die Darstellung jetzt Windows, bisher war sie dunkel. Wer schon gewählt hat, behält seine Wahl. Dunkel stellt man unter Menü › Einstellungen › Darstellung ein.
- Text markieren in PDFs und gescannten Seiten: Ziehen in der Nähe von Text markiert zeichengenau, auch wenn die Texterkennung noch läuft. Ein Dreifachklick markiert den Absatz, Umschalt+Klick markiert ab der letzten Klickstelle. Einen Rahmen zieht man weiter weg vom Text oder mit Strg.
- Die Markierung in erkanntem Text sitzt genau auf den Buchstaben.
- Gedrückte Knöpfe sind überall sichtbar gedrückt und lösen erst beim Loslassen aus; wer die Maus vorher wegzieht, bricht ab. Im Menü und im Update-Fenster gilt das auch für Eingabe- und Leertaste.
- Dateiinformationen: nach Datei, Bild, Beschreibung und System gegliedert, ohne doppelte Angaben. Der Titel bleibt beim Rollen stehen, ein schmaler Rollbalken zeigt die Stelle, das offene Eingabefeld ist umrandet. Komprimierte und verschlüsselte Dateien sind als solche erkennbar.
- Kontextmenü auf niedrigen Bildschirmen: Was nicht hineinpasst, erreicht man mit dem Mausrad oder den Pfeiltasten.
- Filmstreifen: Kein Vorschaubild bleibt mehr leer, wenn Windows es im ersten Anlauf nicht liefert.
- Lässt sich eine Ton- oder Videodatei nicht abspielen, steht eine kurze Meldung statt des Windows-Fehlertextes da; fehlt ein Audiogerät, wird das genannt.
- Nutzungsstatistik: Der Hinweis im Setup und beim ersten Start sowie die zugehörigen Befehle entfallen.
- Startfenster mit der Tastatur: Tab wählt einen Knopf, Enter oder Leertaste löst ihn aus.
- Kalenderdateien zeigen Zeiten in Weltzeit (UTC) als Ortszeit.
- Neue Fassung des Logos.

### English
- English user interface: menu, help, messages and file information are available in German and English. The language follows Windows; Menu › Settings › Language sets it.
- Light or dark: without a choice of your own, the appearance now follows Windows; it used to be dark. If you have already chosen, your choice stays. Set Dark under Menu › Settings › Appearance.
- Selecting text in PDFs and scanned pages: dragging near text selects it character by character, even while text recognition is still running. A triple click selects the paragraph, Shift+click selects from the last clicked position. Draw a frame further away from the text or with Ctrl.
- The selection in recognized text sits exactly on the letters.
- Pressed buttons look pressed everywhere and act on release; moving the mouse away first cancels. In the menu and the update window this also applies to Enter and Space.
- File information: grouped into File, Image, Description and System, without duplicate entries. The title stays in place while scrolling, a slim scroll bar shows the position, the open input field has a frame. Compressed and encrypted files are recognizable as such.
- Context menu on low screens: use the mouse wheel or the arrow keys to reach what does not fit.
- Filmstrip: no thumbnail stays empty any more when Windows fails to deliver it at the first attempt.
- If an audio or video file cannot be played, a short message appears instead of the Windows error text; a missing audio device is named.
- Usage statistics: the notice in the setup and at first start and the related commands are gone.
- Start window by keyboard: Tab selects a button, Enter or Space presses it.
- Calendar files show times in universal time (UTC) as local time.
- New version of the logo.

## [1.9.2] – 2026-12-23

### Deutsch
- Neues Update-Fenster: dunkel mit Logo, installierte und neue Version nebeneinander, Versionshinweise gegliedert in Neu, Verbessert und Behoben (auch für übersprungene Versionen). Ohne Wahl startet die Installation nach 60 Sekunden von selbst; ein Balken und die Sekunden im Knopf zeigen den Countdown, „Später“ bricht ab.
- Nutzungsstatistik beim Start und danach höchstens alle drei Stunden, solange AllFileViewer läuft (bisher höchstens einmal am Tag).
- Nach einem Update zeigt AllFileViewer beim ersten Start einmal „Update installiert“ mit allen Neuerungen seit der vorherigen Version.
- Kontextmenü neu geordnet: „Öffnen in“ statt „Öffnen mit“, „Löschen“ statt „In den Papierkorb“ (die Datei landet weiter im Papierkorb), „Eigenschaften“ bei den Dateiaktionen, „Links drehen“ vor „Rechts drehen“; Dateiinformationen, Navigationszeile und Filmstreifen stehen unter „Einstellungen“ (Tasten I, N, F bleiben).
- „Öffnen in“ listet die Programme von A bis Z; gleichnamige Programme zeigen ihre Version.
- Helle Darstellung: Menü › Einstellungen › Darstellung mit Dunkel (Standard), Hell und Wie Windows.
- Office-Dateien und E-Mails öffnen beim Zurückblättern sofort: die letzten drei Windows-Vorschauen bleiben geladen.
- Code wird auch in .txt-, .log- oder .cfg-Dateien erkannt und eingefärbt (JSON, XML, HTML, SQL, Skripte mit `#!`); JSON und gepresstes XML werden eingerückt. **G** (oder Menü › Einstellungen › Code gliedern) zeigt den Text wie in der Datei.

### English
- New update window: dark with the logo, installed and new version side by side, release notes grouped into New, Improved and Fixed (also for skipped versions). Without a choice, installation starts on its own after 60 seconds; a bar and the seconds in the button show the countdown, “Später” (Later) cancels it.
- Usage statistics at startup and then at most every three hours while it is running (previously at most once a day).
- After an update, AllFileViewer shows “Update installed” once on first start, with everything new since the previous version.
- Context menu reordered: “Öffnen in” instead of “Öffnen mit”, “Löschen” instead of “In den Papierkorb” (the file still goes to the Recycle Bin), “Eigenschaften” among the file actions, rotate left before rotate right; file information, navigation bar and filmstrip are under “Einstellungen” (keys I, N, F stay).
- “Öffnen in” lists the apps from A to Z; apps with the same name show their version.
- Light appearance: Menu › Einstellungen › Darstellung with Dunkel (dark, default), Hell (light) and Wie Windows (follow Windows).
- Office files and e-mails open instantly when you go back: the last three Windows previews stay loaded.
- Code is also recognized and colored in .txt, .log or .cfg files (JSON, XML, HTML, SQL, scripts with `#!`); JSON and compressed XML are indented. **G** (or Menu › Einstellungen › Code gliedern) shows the text as it is in the file.

## [1.9.1] – 2026-12-22

### Deutsch
- Nutzungsstatistik: AllFileViewer sendet höchstens einmal am Tag die Programmversion, die Art der Installation (Setup oder Portable), das Datum, die gerundete Laufzeit und eine zufällige Kennung dieser Installation an software.solutions.foryou.at, ohne Dateinamen oder Inhalte. Davor erscheint einmal ein Hinweis (im Setup auf der letzten Seite, sonst als Fenster); Einzelheiten stehen in der Hilfe (F1) unter „Über“. Die Deinstallation lässt die Daten dieser Installation auf dem Server löschen.
- Umbenennen nur in Groß- und Kleinschreibung klappt auch mit Umlauten („über.jpg“ → „Über.jpg“).
- Protokolle mit einem einzelnen NUL-Zeichen oder farbiger Ausgabe erscheinen als Text, nicht als Hexansicht.
- Kalenderdateien: Termine ohne Abschlusszeile werden gezeigt; ein unlesbarer Beginn gilt nicht mehr als ganztägig.
- Dateityp in GIF ändern rechnet die Farben auf eine eigene Palette mit 256 Farben um.
- afv-cad.exe trägt das App-Symbol.
- Vorladen fragt die Dateigrößen nicht mehr einzeln ab.

### English
- Usage statistics: AllFileViewer sends the program version, the installation type (setup or portable), the date, the rounded run time and a random ID for this installation to software.solutions.foryou.at at most once a day, without file names or contents. A notice appears once beforehand (on the last setup page, otherwise as a window); details are in the help (F1) under “Über”. Uninstalling has the data for this installation deleted on the server.
- Renaming that only changes upper and lower case also works with umlauts (“über.jpg” → “Über.jpg”).
- Logs with a single NUL character or colored output are shown as text, not as a hex view.
- Calendar files: events without a closing line are shown; an unreadable start no longer counts as all-day.
- Changing the file type to GIF converts the colors to a 256-color palette of their own.
- afv-cad.exe carries the app icon.
- Preloading no longer queries file sizes one by one.

## [1.9.0] – 2026-12-22

### Deutsch
- Dateiinformationen mit Aktionen: Datei umbenennen und verschieben, Bildgröße, Dateigröße (Zielgröße), Dateityp, Farbtiefe und Auflösung ändern (Original ersetzen oder Kopie), Attribute umschalten, Erstelldatum ändern; Copyright, Kamera und Firma lassen sich eintragen. Besitzer und Computer entfallen. Bei kleinen Bildern ist die Leiste höher als das Bild.
- Video und Audio: Wiedergabeleiste mit Abspielen/Anhalten, Fortschrittsbalken zum Klicken und Ziehen und Geschwindigkeit 0,5× bis 2×.
- Texterkennung (Strg+Umschalt+T) kopiert sofort; mit Rahmen nur den Text darin. Ohne Rahmen erinnert ein abschaltbarer Hinweis daran (Menü › Einstellungen).
- Strg+D und „Als Standard-App für .jpg festlegen“ öffnen die Windows-Auswahl „Wie möchten Sie … öffnen?“; ein Assistent führt durch die Einstellungen, falls nötig, und meldet den Erfolg.
- Logo als reine Flächen gezeichnet: keine Stufen an den Kanten mehr.
- Updates: Suche höchstens stündlich, auch beim Öffnen einer Datei, wenn das Fenster lange offen ist.
- Programm beenden mit zweimal Esc; aus einem angeklickten Word- oder Excel-Dokument führt Esc zuerst zurück.
- Die zwei vorigen und zwei nächsten Dateien werden vorgeladen (bis 64 MB); kleine Bilder füllen das Fenster.
- Kalenderdateien (.ics, .ical) mit Terminen und Knopf „In Kalender übernehmen“; .cfg und andere Textdateien als Text, Binärdateien als Hexansicht.
- Setup: Hinweis zum Anheften an die Taskleiste.

### English
- File information with actions: rename and move the file, change image size, file size (target size), file type, color depth and resolution (replace the original or save a copy), toggle attributes, change the creation date; copyright, camera and company are editable. Owner and computer are gone. For small images the panel is taller than the image.
- Video and audio: playback bar with play/pause, a seek bar to click and drag, and speed from 0.5× to 2×.
- Text recognition (Ctrl+Shift+T) copies right away; with a frame only the text inside it. Without a frame a hint (can be turned off under Menu › Settings) says so.
- Ctrl+D and “Set as default app for .jpg” open the Windows “How do you want to open …?” dialog; if needed, a guide leads through Settings and reports success.
- Logo drawn from filled shapes only: no more jagged edges.
- Updates: checked at most hourly, also when opening a file in a long-running window.
- Quit with Esc twice; in a clicked Word or Excel document Esc first returns to the viewer.
- The two previous and two next files are preloaded (up to 64 MB); small images fill the window.
- Calendar files (.ics, .ical) with events and an “Add to calendar” button; .cfg and other text files shown as text, binary files as a hex view.
- Setup: hint on pinning to the taskbar.

## [1.8.0] – 2026-12-22

### Deutsch
- Dateiinformationen (I, früher Infoleiste): alle Angaben, die Windows zur Datei kennt, auch Kamera, Autor, Titel und Markierungen; änderbare Werte lassen sich direkt bearbeiten. Die Leiste ist so hoch wie das Bild.
- Navigationszeile mit N aus- und einblenden; dort neu − und + zum Zoomen.
- Texterkennung mit Strg+Umschalt+T; ein Foto ohne Text liefert keine Zeichenreste mehr.
- Kopieren und Texterkennung bestätigen sich mit kurzem Aufblitzen und einem Ton.
- Links drehen auch mit L; „Dateipfad kopieren“ steht im Menü direkt unter „Im Explorer anzeigen“.
- Datei mit der rechten Maustaste ins Upload-Feld einer Webseite oder in den Explorer ziehen.
- Manuelle Update-Suche meldet ihr Ergebnis in einem Fenster.
- Startfenster: Logo sauberer gezeichnet und bis an den oberen Fensterrand.
- „Windows Portable“ statt „portable Fassung“; Impressum gekürzt.

### English
- File information (I, formerly info panel): every property Windows knows for the file, including camera, author, title and tags; editable values can be changed in place. The panel is as tall as the image.
- Show or hide the navigation bar with N; it now has − and + to zoom.
- Text recognition with Ctrl+Shift+T; a photo without text no longer yields stray characters.
- Copy and text recognition confirm with a short flash and a sound.
- Rotate left also with L; “Dateipfad kopieren” (copy file path) is right below “Im Explorer anzeigen” in the menu.
- Drag the file with the right mouse button into a web page upload field or File Explorer.
- A manual update check shows its result in a dialog.
- Start window: logo drawn more cleanly and up to the top edge of the window.
- “Windows Portable” wording; shorter legal notice.

## [1.7.0] – 2026-12-22

### Deutsch
- Neues Symbol und Logo: die farbige Blende mit Stern. Das Startfenster zeigt es groß im Hintergrund, die Knöpfe liegen auf einer Karte darüber, jeweils mit ihrem Tastenkürzel (auch Strg+D für „Als Standard-App festlegen“).
- Statuszeile unten: Hinweise und Fehler gut lesbar auf eigenem Grund, sonst Seite und Zoom; dazu ‹ › zum Blättern, die Position im Ordner, „Hilfe“ und „Menü“. Im Vollbild erscheint sie am unteren Rand.
- Neue Hilfe (F1) als eigene Seite im Fenster: Tasten und Maus übersichtlich in Karten, unter „Über“ Version, Updates, Lizenz, Impressum und Datenschutz.
- Eigenes dunkles Kontextmenü; die Pfeile der Untermenüs stehen bündig mit den Tastenkürzeln.
- „Öffnen mit“ zeigt die passenden Programme direkt im Menü, wie im Explorer.
- Ist AllFileViewer Standard-App für einen Dateityp, öffnen Enter und Doppelklick die Datei im Programm, das es vorher war.
- Weitere Fenster: Strg+N oder ein neuer Start ohne Datei öffnet ein zusätzliches Fenster.
- Strg+Win+T erkennt den Text des Bildes bzw. der Seite und kopiert ihn.
- Updates kommen im Hintergrund: Die neue Version wird geladen, sobald alles andere fertig ist, und beim Beenden fragt AllFileViewer, ob sie jetzt installiert werden soll.
- Das Setup ist nur noch etwa so groß wie die ZIP (eigener kleiner Setup-Starter).

### English
- New icon and logo: the colored aperture with a star. The start window shows it large in the background with the buttons on a card above it, each with its keyboard shortcut (including Ctrl+D for “set as default app”).
- Status bar at the bottom: hints and errors clearly readable on their own background, otherwise page and zoom; plus ‹ › to browse, the position in the folder, “Hilfe” (help) and “Menü” (menu). In full screen it appears at the bottom edge.
- New help (F1) as a page in the window: keys and mouse in clear cards; “Über” (about) has version, updates, license, legal notice and privacy.
- Own dark context menu; submenu arrows line up with the shortcuts.
- “Open with” lists the matching apps right in the menu, as in File Explorer.
- If AllFileViewer is the default app for a file type, Enter and double click open the file in the app that was the default before.
- More windows: Ctrl+N or starting again without a file opens another window.
- Ctrl+Win+T recognizes the text of the image or page and copies it.
- Updates arrive in the background: the new version is downloaded once everything else has loaded, and on exit AllFileViewer asks whether to install it now.
- The setup is now about the size of the ZIP (own small setup launcher).

## [1.6.0] – 2026-12-22

### Deutsch
- Installer wie bei KLAAS: AllFileViewer-1.6.0-setup.exe führt durch die Installation (Lizenz, Fortschritt, „jetzt starten“), nur für den eigenen Windows-Benutzer und ohne Administratorrechte. Die ZIP bleibt als Portable-Fassung.
- Updates wie bei KLAAS: Gibt es eine neue Version, fragt ein Dialog „Neue Version verfügbar“ mit den Neuerungen; „Jetzt installieren“ aktualisiert und startet neu. Strg+U und „Nach Updates suchen“ im Kontextmenü suchen sofort.
- Texterkennung wie im Snipping Tool: In Fotos, Bildschirmfotos und gescannten PDF-Seiten wird Text erkannt, sobald die Maus darüber steht, und lässt sich markieren und kopieren. Das Öffnen wird dadurch nicht langsamer.
- Strg+V zeigt den Inhalt der Zwischenablage: kopierte Dateien, Bilder und Text. Im Startfenster gibt es dafür einen Knopf.
- Die angezeigte Datei lässt sich hinausziehen, etwa in ein Upload-Feld einer Webseite: am Symbol in der Titelleiste oder mit Alt+Ziehen.
- Ohne Datei gestartet, öffnet AllFileViewer nicht mehr von selbst die zuletzt angesehene Datei. Das Startfenster bietet dafür „Zuletzt geöffnete Datei erneut öffnen“ an.

### English
- Installer as in KLAAS: AllFileViewer-1.6.0-setup.exe guides through the installation (license, progress, “start now”), for your own Windows user only and without administrator rights. The ZIP stays as the portable version.
- Updates as in KLAAS: when a new version is available, a dialog “New version available” shows what is new; “Install now” updates and restarts. Ctrl+U and “Nach Updates suchen” in the context menu check right away.
- Text recognition as in the Snipping Tool: text in photos, screenshots and scanned PDF pages is recognized as soon as the pointer is over it, and can be selected and copied. Opening files does not get slower.
- Ctrl+V shows what is on the clipboard: copied files, images and text. The start window has a button for it.
- The file shown can be dragged out, for example into the upload field of a web page: by the icon in the title bar or with Alt+drag.
- Started without a file, AllFileViewer no longer opens the last file by itself. The start window offers “Zuletzt geöffnete Datei erneut öffnen” (open the last file again) instead.

## [1.5.0] – 2026-12-19

### Deutsch
- Markieren und Kopieren wie in der Vorschau am Mac. In PDFs, Text, Quellcode, Markdown und ZIP-Inhaltslisten wird der Mauszeiger über Text zum I-Balken. Ziehen markiert Text, auch über mehrere Seiten. Ein Doppelklick markiert ein Wort, ein Dreifachklick die Zeile, Umschalt+Klick erweitert die Markierung. Strg+A markiert alles, Strg+C kopiert den Text.
- Neben Text und in Bildern, SVG, CAD-Zeichnungen und Bildern im ZIP zieht man einen Rahmen auf. Bei Rasterbildern zeigt der Rahmen die Größe in Pixeln. Strg+C kopiert den Ausschnitt in voller Auflösung, Vektorseiten werden dafür feiner gerendert.
- Ein vergrößertes Foto verschiebt man weiter durch Ziehen, Umschalt+Ziehen zieht dort einen Rahmen. Mit gedrückter mittlerer Maustaste verschiebt man immer. Esc hebt eine Markierung auf.
- Die Textebene einer Seite wird erst gelesen, wenn die Maus über der Seite steht. Öffnen und Anzeigen bleiben dadurch so schnell wie bisher.

### English
- Selecting and copying as in macOS Preview. In PDFs, text, source code, Markdown and ZIP listings the pointer turns into an I-beam over text. Dragging selects text, also across pages. A double click selects a word, a triple click the line, Shift+click extends the selection. Ctrl+A selects all, Ctrl+C copies the text.
- Beside text and in images, SVG, CAD drawings and images in ZIP files, dragging draws a rectangle. On raster images it shows its size in pixels. Ctrl+C copies that area at full resolution; vector pages are rendered finer for it.
- A zoomed-in photo is still panned by dragging, Shift+drag draws a rectangle there. Dragging with the middle mouse button always pans. Esc clears a selection.
- The text layer of a page is only read when the pointer is over that page, so opening and showing files stays as fast as before.

## [1.4.0] – 2026-12-18

### Deutsch
- winmail.dat (Outlook-TNEF) wird angezeigt, auch unter anderem Namen, erkannt am Inhalt. Zu sehen sind Betreff, Absender, Empfänger, Datum und der formatierte Nachrichtentext (HTML, RTF auch komprimiert, sonst Text) mit Bildern im Text.
- Anhänge stehen in einer Leiste unter der Nachricht. Ein Klick öffnet sie in AllFileViewer, ← / → blättert zwischen ihnen, die Rücktaste führt zur Nachricht zurück. ⤓ speichert einen Anhang, „Alle speichern …“ (Strg+S) alle in einen Ordner. Eingebettete Outlook-Nachrichten öffnen sich als eigene Nachricht.
- Aus Sicherheitsgründen laufen keine Skripte, und Bilder aus dem Internet werden nicht nachgeladen (keine Zählpixel).

### English
- winmail.dat (Outlook TNEF) is shown, also under other names, detected by content. It shows subject, sender, recipients, date and the formatted message text (HTML, RTF including compressed RTF, otherwise plain text) with inline images.
- Attachments are listed in a bar below the message. A click opens one in AllFileViewer, ← / → steps through them, Backspace returns to the message. ⤓ saves one attachment, "Alle speichern …" (Ctrl+S) saves all of them to a folder. Embedded Outlook messages open as messages of their own.
- For safety, scripts do not run and images from the internet are not loaded (no tracking pixels).

## [1.3.0] – 2026-12-18

### Deutsch
- Rechtsklick auf eine Datei im Explorer: direkter Eintrag „AllFileViewer“ mit Symbol (klassisches Menü). Die Installation richtet ihn ein, die Deinstallation entfernt ihn.
- Strg+D (als Standard festlegen) öffnet direkt die Seite Standard-Apps → AllFileViewer der Einstellungen statt des Windows-Hinweises „Um die Standard-Apps zu ändern …“.

### English
- Right-click on a file in Explorer: direct entry “AllFileViewer” with icon (classic menu). Installing adds it, uninstalling removes it.
- Ctrl+D (set as default) opens Settings → Default apps → AllFileViewer directly instead of the Windows notice pointing there.

## [1.2.0] – 2026-12-15

### Deutsch
- STEP-Modelle (.stp, .step; AP203, AP214, AP242) und IFC-Gebäudemodelle (.ifc; IFC2X3, IFC4, IFC4X3) in der 3D-Ansicht. IFC mit Fenster- und Türöffnungen.
- Beide liest das neue Hilfsprogramm afv-cad.exe in einem eigenen Prozess mit Zeit- und Speichergrenze: Eine fehlerhafte Datei zeigt „nicht darstellbar“, der Viewer läuft weiter und startet so schnell wie bisher.

### English
- STEP models (.stp, .step; AP203, AP214, AP242) and IFC building models (.ifc; IFC2X3, IFC4, IFC4X3) in the 3D view. IFC with window and door openings.
- Both are read by the new helper afv-cad.exe in a process of its own with time and memory limits: a faulty file shows "nicht darstellbar", the viewer keeps running and starts as fast as before.

## [1.1.1] – 2026-12-15

### Deutsch
- DWG und DXF: Linientypen werden gezeichnet (gestrichelt, strichpunktiert, gepunktet), mit dem Linientypfaktor der Zeichnung.
- Musterschraffuren erscheinen mit ihrem Muster, zugeschnitten auf den Rand.
- Layouts (Papierbereich): Jedes eingerichtete Layout ist eine eigene Seite nach dem Modellbereich, mit seinen Ansichtsfenstern; Bild ↓ blättert. Die Infoleiste nennt die Seiten.
- Eingebundene Rasterbilder (PNG, JPEG, GIF, WebP) werden gezeigt, wenn die Bilddatei am gespeicherten Ort oder neben der Zeichnung liegt; sonst erscheint ihr Rahmen.

### English
- DWG and DXF: line types are drawn (dashed, dash-dot, dotted), using the drawing's line type scale.
- Pattern hatches show their pattern, clipped to the boundary.
- Layouts (paper space): every set-up layout is a page of its own after the model space, with its viewports; Page Down turns the page. The info bar lists the pages.
- Attached raster images (PNG, JPEG, GIF, WebP) are shown when the image file is at its stored location or next to the drawing; otherwise their frame appears.

## [1.1.0] – 2026-12-15

### Deutsch
- DWG- und DXF-Zeichnungen (DWG von R12 bis 2018): Der Modellbereich wird gezeichnet, mit Layerfarben, Blöcken, Bemaßungen, Texten und Volltonschraffuren; Linien bleiben bei jedem Zoom fein. Ausgeblendete und gefrorene Layer bleiben unsichtbar.
- Eingebettete Vorschaubilder für DWG (wenn die Zeichnung nicht lesbar ist), SketchUp (.skp), Fusion (.f3d, .f3z) und DWF/DWFx; die Infoleiste zeigt dann „Vorschaubild“.
- OBJ-Modelle in der 3D-Ansicht.

### English
- DWG and DXF drawings (DWG from R12 to 2018): the model space is drawn with layer colors, blocks, dimensions, text and solid hatches; lines stay fine at every zoom. Hidden and frozen layers stay invisible.
- Embedded preview images for DWG (when the drawing cannot be read), SketchUp (.skp), Fusion (.f3d, .f3z) and DWF/DWFx; the info bar then shows "Vorschaubild".
- OBJ models in the 3D view.

## [1.0.1] – 2026-12-15

### Deutsch
- Neue Tastenkürzel: Alt+Enter öffnet die Eigenschaften der Datei, Umschalt+Enter „Öffnen mit“, E zeigt die Datei markiert im Explorer.
- Kontextmenü nach Gruppen geordnet: Öffnen, Ansicht, Datei, Standardviewer, Hilfe; jeder Eintrag zeigt sein Tastenkürzel.
- Untermenü „Rasteransicht“ mit 1, 1 × 2, 1 × 3, 2 × 2, 2 × 3, 3 × 3 und neu 4 × 4 (16 Seiten); die aktive Ansicht ist abgehakt. Untermenü „Zoom“ mit Vergrößern, Verkleinern, Einpassen, Originalgröße und Seitenbreite.
- Rasteransicht: Ein Klick auf eine Kachel zeigt diese Seite bzw. Datei einzeln, ein Doppelklick öffnet sie im Standardprogramm; die Kachel unter dem Mauszeiger bekommt einen dezenten Rahmen. Mit der Taste der Rasteransicht geht es ab der aktuellen Seite zurück ins Raster.
- Das Über-Fenster (F1) listet die Tastenkürzel.

### English
- New shortcuts: Alt+Enter opens the file properties, Shift+Enter "Open with", E shows the file selected in File Explorer.
- Context menu grouped: open, view, file, default viewer, help; every item shows its shortcut.
- Submenu "Rasteransicht" (grid view) with 1, 1 × 2, 1 × 3, 2 × 2, 2 × 3, 3 × 3 and new 4 × 4 (16 pages); the active view is checked. Submenu "Zoom" with zoom in, zoom out, fit, actual size and fit width.
- Grid view: a click on a tile shows that page or file on its own, a double click opens it in the default app; the tile under the pointer gets a subtle frame. The grid key returns to the grid from the current page.
- The About window (F1) lists the keyboard shortcuts.

## [1.0.0] – 2026-12-15

### Deutsch
- ESC beendet auch nach einem einzelnen Druck auf Alt sofort. Bisher hielt Alt das Fenster im Menümodus, und das erste ESC beendete nur diesen.
- Der Hinweis auf ein verfügbares Update bleibt 10 Sekunden statt 2,5 Sekunden stehen.
- Messung: Die Regressionsschranke vergleicht im selben Lauf abwechselnd mit dem Vorgänger, nach einer Ruhephase des Rechners; Messzeilen aus zwei Threads mischen sich nicht mehr.

### English
- Esc now quits right away even after a single press of Alt, which used to leave the window in menu mode so that the first Esc only left that mode.
- The notice about an available update now stays for 10 seconds instead of 2.5.
- Measurement: the regression gate compares against the previous build alternately in the same run, after the machine has settled; measurement lines from two threads no longer mix.

## [0.1.0-rc.2] – 2026-12-15

### Deutsch
- Dateisymbole: von 16 bis 31 px einheitlich die Zeile statt Schrift, ab 32 px die Endung, mit der Grundlinie auf ganzen Pixeln.
- Beenden ohne Absturz: Bisher brach jedes Schließen mit einem Fehlerbericht von Windows ab (c0000409), weil beim Prozessende noch auf den bereits beendeten Schreib-Thread der Position gewartet wurde.
- Versionsangaben in der Programmdatei: „Öffnen mit“ zeigt „AllFileViewer“ statt „allfileviewer.exe“, die Dateieigenschaften zeigen die Version.
- Messung: Stufen des Bilddekodierens („dek-offen“, „dek-vorschau“, „dek-bild“) für die Ursachensuche.

### English
- File icons: a bar instead of text from 16 to 31 px, the extension from 32 px, with the baseline on whole pixels.
- Closing no longer crashes: every exit used to end in a Windows error report (c0000409) because shutdown waited for the position writer thread after Windows had already ended it.
- Version information in the program file: "Open with" shows "AllFileViewer" instead of "allfileviewer.exe", file properties show the version.
- Measurement: image decoding stages ("dek-offen", "dek-vorschau", "dek-bild") for finding causes.

## [0.1.0-rc.1] – 2026-12-14

### Deutsch
- Bilder (alle WIC-Codecs) und PDF (PDFium), GPU-Darstellung mit Direct2D.
- Blättern in und zwischen Dateien, Touchpad-Gesten, Zoom, Vollbild, Esc beendet.
- Letzte Position wird laufend und absturzsicher gespeichert, Strg+L springt dorthin.
- Nachbardateien werden vorgeladen; PDFs erst grob, dann scharf; große Bilder gekachelt.
- Im Standardprogramm öffnen (Enter, Doppelklick), Kontextmenü, Drehen (R).
- Aussortieren: Entf in den Papierkorb, Alt+Ziffer 1–9 in Zielordner (Umschalt+Ziffer legt fest).
- Infoleiste mit EXIF bzw. PDF-Angaben, Kopieren (Strg+C), Suche im PDF (Strg+F, F3), Filmstreifen (F).
- Reihenfolge wie im offenen Explorer-Fenster; ein zweiter Start nutzt das offene Fenster.
- Fehlt ein Codec (HEIC, AVIF, RAW), führt ein Knopf zur Store-Erweiterung.
- Neue Formate: JPEG XL, SVG (scharf bei jedem Zoom), Text und Quellcode mit Syntaxfarben, Markdown gestaltet, gepresstes JSON/XML eingerückt, ZIP/CBZ ohne Entpacken (Bilder als Seiten, sonst Inhaltsliste).
- Installation pro Benutzer ohne Administratorrechte, Eintrag unter „Installierte Apps“, Startmenü; Registrierung für alle Dateitypen als Kandidat (Standard wählt der Benutzer in den Einstellungen).
- Startfenster ohne Datei (Öffnen, Installieren bzw. Standard-App festlegen), Strg+O, Dateien ins Fenster ziehen.
- Office-Dokumente, E-Mails (.eml, .msg) u. a. über die installierten Windows-Vorschauhandler.
- 3D-Modelle (STL, 3MF) mit Direct3D 11, mit der Maus drehbar, Rad zoomt.
- Videos zeigen ihr erstes Bild, Audiodateien ihre Wellenform (Media Foundation), mit Dauer in der Infoleiste.
- Startfenster-Knöpfe lösen erst beim Loslassen aus; Fenstertitel mit Halbgeviertstrich.
- Auto-Update: einmal am Tag im Hintergrund, Hinweis im Fenster, Strg+U installiert; Paket mit SHA-256 und ECDSA-Signatur geprüft; Kanäle stable/rc (`--kanal-rc`, `--kanal-stable`), abschaltbar (`--updates-aus`).
- Bedienelemente und Texte im Fenster skalieren mit der Bildschirmskalierung (DPI).
- 3D-Abmessungen mit Dezimalkomma; Comic-Seiten (CBZ) beachten die EXIF-Drehung; SVG zeigt eingebettete Bilder; PDF-Suchtreffer markieren auch das letzte Zeichen ganz.
- Strg+D: als Standard für den Typ der angezeigten Datei festlegen (Windows-Dialog genau für diese Endung, nur HKCU).
- F1 (und Kontextmenü): Über-Fenster mit Impressum, Lizenz und Haftung, Datenschutz (DE/EN); E-Mail-Adresse per Link in die Zwischenablage; LICENSE.txt und THIRD-PARTY-NOTICES.txt (mit allen Crate-Lizenzen) liegen jedem Build bei.
- Auto-Update aktiv: Release-Schlüssel eingetragen.
- Eigene Dateisymbole je Typ: Endung auf einem Blatt in der Farbe der Typgruppe; Fotos und Videos behalten die Miniaturansicht.
- Video und Audio spielen beim Öffnen; Leertaste hält an bzw. spielt weiter, am Ende geht sie zur nächsten Datei.
- Mehrfachansicht mit den Tasten 2, 3, 4, 6, 8, 9: Seiten nebeneinander bzw. die nächsten Dateien vom gleichen Typ; Blättern um eine ganze Ansicht.
- Der Leertasten-Dienst für den Explorer entfällt; Installation und Update entfernen ihn samt Autostart.

### English
- Images (all WIC codecs) and PDF (PDFium), GPU rendering with Direct2D.
- Paging within and between files, touchpad gestures, zoom, full screen, Esc quits.
- The last position is saved continuously and survives crashes; Ctrl+L jumps back to it.
- Neighboring files are preloaded; PDFs render coarse first, then sharp; large images load in tiles.
- Open in the default app (Enter, double-click), context menu, rotate (R).
- Culling: Del moves to the Recycle Bin, Alt+digit 1–9 moves to target folders (Shift+digit sets them).
- Info panel with EXIF or PDF details, copy (Ctrl+C), find in PDF (Ctrl+F, F3), filmstrip (F).
- File order follows the open File Explorer window; a second launch reuses the open window.
- If a codec is missing (HEIC, AVIF, RAW), a button opens the Store extension.
- New formats: JPEG XL, SVG (sharp at any zoom), text and source code with syntax colors, rendered Markdown, minified JSON/XML pretty-printed, ZIP/CBZ without extracting (images as pages, otherwise the list of entries).
- Per-user installation without administrator rights, entry under “Installed apps”, Start menu; registered as a candidate for all file types (the user picks the default in Settings).
- Start window without a file (open, install or set as default app), Ctrl+O, drag files into the window.
- Office documents, e-mails (.eml, .msg) and more through the installed Windows preview handlers.
- 3D models (STL, 3MF) with Direct3D 11, rotate with the mouse, wheel zooms.
- Videos show their first frame, audio files their waveform (Media Foundation), with the duration in the info panel.
- Start window buttons trigger on release only; window title uses an en dash.
- Auto-update: checks once a day in the background, notice in the window, Ctrl+U installs; package verified by SHA-256 and ECDSA signature; channels stable/rc (`--kanal-rc`, `--kanal-stable`), can be turned off (`--updates-aus`).
- Controls and text in the window scale with the display scaling (DPI).
- 3D dimensions use a decimal comma; comic pages (CBZ) honor EXIF rotation; SVG shows embedded images; PDF search highlights cover the last character fully.
- Ctrl+D: set as default for the type of the file shown (Windows dialog for exactly this extension, HKCU only).
- Own file icons per type: the extension on a sheet in the color of the type group; photos and videos keep their thumbnails.
- Video and audio play on open; Space pauses and resumes, at the end it moves to the next file.
- Multi view with keys 2, 3, 4, 6, 8, 9: pages side by side or the next files of the same type; paging moves a whole view.
- The File Explorer Space service is gone; installation and updates remove it together with its autostart.
