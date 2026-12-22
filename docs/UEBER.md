# AllFileViewer {VERSION}

Schneller Datei-Viewer für Windows. Alle Tastenkürzel zeigt die Hilfe (F1) unter „Tasten“ und „Maus“.

## Impressum

Software.Solutions.ForYou.at\
Inhaber: Carsten Rieder\
Fischlstraße 61, A-9020 Klagenfurt, Österreich\
E-Mail: {EMAIL_KOPIEREN}

## Datenschutz

Verantwortlich ist der im Impressum genannte Inhaber.

AllFileViewer zeigt Dateien nur auf diesem Rechner an. Inhalte und Dateinamen verlassen den Rechner nicht. Für manche Formate, etwa Office-Dokumente, nutzt das Programm die in Windows
installierten Vorschau-Handler; sie stammen von der jeweils installierten Software und arbeiten lokal.

**Update-Abfrage:** Einmal am Tag fragt das Programm bei software.solutions.foryou.at nach, ob es eine
neue Version gibt (Datei `latest.json`). Dabei erhält der Server die IP-Adresse und die Kennung des
Windows-Downloaddienstes und speichert beides mit dem Zeitpunkt im Serverprotokoll. Weitere Daten werden
bei der Update-Abfrage nicht gesendet, und es gibt kein Konto. Zweck ist die Auslieferung der
Versionsinformation und der sichere Betrieb des Servers; Rechtsgrundlage ist das berechtigte Interesse
(Art. 6 Abs. 1 lit. f DSGVO). Das Protokoll wird nach etwa 31 Tagen gelöscht. Gibt es eine neue Version, lädt das
Programm sie im Hintergrund von derselben Adresse; für IP-Adresse und Serverprotokoll gilt dabei dasselbe. Es prüft
ihre Signatur und fragt beim Beenden, ob sie installiert werden soll.

Abschalten: `allfileviewer.exe --updates-aus` (wieder an: `--updates-an`).

**Nutzungsstatistik:** Beim Start und danach höchstens alle drei Stunden, solange AllFileViewer läuft, sendet AllFileViewer an software.solutions.foryou.at die Programmversion, die Art der Installation (Setup oder Portable), das Datum, die gerundete Laufzeit und eine zufällige Kennung dieser Installation. Die Kennung erzeugt das Programm nur dafür; sie ist nicht aus Gerät, Konto oder Benutzername abgeleitet. Dateinamen, Inhalte und Konten werden nicht gesendet. Die Nutzungsstatistik gehört zum Programm, auch zu Windows Portable, und lässt sich nicht in den Einstellungen abschalten. Zweck ist, mit möglichst wenigen Daten die Zahl der Installationen und die durchschnittliche Laufzeit zu kennen und Weiterentwicklung, Wartung und Server danach auszurichten; Rechtsgrundlage ist das berechtigte Interesse (Art. 6 Abs. 1 lit. f DSGVO). Die Daten sind pseudonym, und wir verknüpfen sie mit nichts anderem. Die IP-Adresse speichert das Statistik-Skript nicht; sie steht wie bei der Update-Abfrage im Serverprotokoll. Server und Hoster sind dieselben wie bei der Update-Abfrage; die Daten bleiben in der EU. Die Einträge zu einer Kennung löschen wir nach einem Widerspruch, spätestens 12 Monate nach der letzten Übermittlung; zusammengefasste Zahlen ohne Kennung bewahren wir auf.

Widerspruch (Art. 21 DSGVO): jederzeit mit `allfileviewer.exe --statistik-aus` oder über das Impressum. AllFileViewer sendet dann nichts mehr, bittet den Server, die Daten dieser Installation zu löschen, und löscht die Kennung auf diesem Rechner; ohne Internetverbindung holt es die Löschbitte beim nächsten Start nach. AllFileViewer lässt sich danach weiter verwenden. Wieder an: `--statistik-an` (mit neuer Kennung).

Einstellungen (letzte Position, Zielordner) und die Kennung der Nutzungsstatistik liegen nur in diesem Benutzerkonto unter
`HKEY_CURRENT_USER\Software\AllFileViewer` und `%LOCALAPPDATA%\AllFileViewer`. Die Deinstallation
entfernt beides.

**Ihre Rechte:** Auskunft, Berichtigung, Löschung, Einschränkung der Verarbeitung und Widerspruch;
Kontakt über das Impressum. Beschwerden sind bei der Österreichischen Datenschutzbehörde (dsb.gv.at)
möglich.

## Lizenz und Haftung

AllFileViewer ist kostenlos und steht unter der folgenden MIT-Lizenz. Gegenüber Verbrauchern bleibt die
gesetzliche Haftung bei Vorsatz, grober Fahrlässigkeit und Personenschäden unberührt.

{LICENSE}

## Bibliotheken von Dritten

{THIRD_PARTY}

---

# AllFileViewer {VERSION}

Fast file viewer for Windows. All keyboard shortcuts are listed in the help (F1); the help is in German for now, its tabs are “Tasten” (keys) and “Maus” (mouse).

## Legal notice

Software.Solutions.ForYou.at\
Owner: Carsten Rieder\
Fischlstrasse 61, A-9020 Klagenfurt, Austria\
Email: {EMAIL_COPY}

## Privacy

The controller is the owner named in the legal notice.

AllFileViewer displays files only on this computer. Contents and file names do not leave the computer. For some formats, such as Office documents, the program uses the preview handlers
installed in Windows; they come from the software you have installed and work locally.

**Update check:** Once a day the program asks software.solutions.foryou.at whether a new version is
available (file `latest.json`). The server receives the IP address and the identifier of the Windows
download service and stores both with the time in its server log. No other data is sent with the
update check, and there is no account. The purpose is to deliver the version information and to operate the
server securely; the legal basis is legitimate interest (Art. 6(1)(f) GDPR). The log is deleted after
about 31 days. If a new version is available, the program downloads it in the background from the same
address; the same applies to the IP address and the server log. It verifies the signature and asks on
exit whether to install it.

Turn off: `allfileviewer.exe --updates-aus` (turn on again: `--updates-an`).

**Usage statistics:** At startup and then at most every three hours while it is running, AllFileViewer sends the program version, the installation type (setup or portable), the date, the rounded run time and a random ID of this installation to software.solutions.foryou.at. The program creates the ID only for this purpose; it is not derived from the device, an account or the user name. No file names, contents or accounts are sent. The usage statistics are part of the program, including Windows Portable, and cannot be turned off in the settings. The purpose is to know, with as little data as possible, the number of installations and the average run time, and to plan development, maintenance and servers accordingly; the legal basis is legitimate interest (Art. 6(1)(f) GDPR). The data is pseudonymous, and we do not link it to anything else. The statistics script does not store the IP address; as with the update check, it appears in the server log. Server and host are the same as for the update check; the data stays in the EU. We delete the entries for an ID after an objection, at the latest 12 months after the last transmission; we keep aggregated figures without an ID.

Objection (Art. 21 GDPR): at any time with `allfileviewer.exe --statistik-aus` or via the legal notice. AllFileViewer then stops sending, asks the server to delete the data for this installation and deletes the ID on this computer; without an internet connection, it sends the deletion request at the next start. AllFileViewer can still be used afterwards. Turn on again: `--statistik-an` (with a new ID).

Settings (last position, target folder) and the usage statistics ID are stored only in this user account under
`HKEY_CURRENT_USER\Software\AllFileViewer` and `%LOCALAPPDATA%\AllFileViewer`. Uninstalling removes
both.

**Your rights:** access, rectification, erasure, restriction of processing and objection; contact via
the legal notice. You may lodge a complaint with the Austrian Data Protection Authority (dsb.gv.at).

## License and liability

AllFileViewer is free and licensed under the following MIT License. For consumers, statutory liability
for intent, gross negligence and personal injury remains unaffected.

{LICENSE}

## Third-party libraries

{THIRD_PARTY}
