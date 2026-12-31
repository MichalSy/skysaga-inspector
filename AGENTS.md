# Arbeitsregeln für SkySaga Live-Inspektor

## Ziel und Umgang mit Quellen

- Ziel: lokaler, lesender Rust-Inspektor für möglichst viele Assetklassen aus SkySaga. Build 36731 (Alpha 10) zuerst.
- `game-data/` und `ref-projects/` sind lokale Eingaben, keine Projektartefakte. Nicht patchen, überschreiben, ausführen oder veröffentlichen.
- Nur erlaubte und zugängliche Quellen auswerten. Keine Schutzumgehung, Schlüsselgewinnung oder Änderungen am Originalclient. Unklaren Schutzstatus oder unklare Rechte als offene Grenze dokumentieren.
- Serveremulation getrennt halten. Den Server nicht als Voraussetzung für Katalog, Suche oder Vorschau einführen. Keine Tests gegen fremde Dienste oder echte Konten.
- Originaldaten, Referenzcode, generierte Kataloge, Caches, Nutzerdaten und Geheimnisse nicht einchecken. Beispieldaten für öffentliche Tests selbst erstellen. Lizenz von Quellcode und Rechte an Spieldaten getrennt prüfen.

## Technische Arbeitsweise

- Befunde als lokal bestätigt, aus einer Referenz, abgeleitet oder ungeprüft kennzeichnen. Genauen Pfad, Build und bei Tabellen den Schlüssel oder Feldnamen angeben.
- Dateiendungen und Assetnamen sind Hinweise, kein Formatbeweis. Keine unbekannten Dateien ausführen; HTML oder Skripte nur als Text anzeigen.
- Parser klein und getrennt halten. Größen, Pfade und Referenzen validieren; Teilfehler sollen Katalog und Vorschau nicht blockieren. Kein pauschales Entpacken beim Start.
- Neue Decoder mit synthetischen Positiv- und Negativfällen prüfen. Tests auf lokalen Originaldaten bleiben optional und laden diese Daten nie hoch.
- Referenzprojekte zuerst lesen, nicht ausführen. Keine Übernahme von Code oder Daten ohne vorherige Lizenzprüfung.
- [README.md](README.md) beschreibt das Vorhaben, [docs/ANALYSE.md](docs/ANALYSE.md) enthält technische Befunde und nächste Schritte. Änderungen daran auf Deutsch mit Umlauten und einfachen Satzzeichen halten.
