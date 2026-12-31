# SkySaga Live-Inspektor

SkySaga: Infinite Isles als Andenken erhalten und seine Spielwelt wieder erkundbar machen. Das ist ein inoffizielles, nichtkommerzielles Spaßprojekt. Der erste Baustein ist eine eigenständige Rust-Anwendung, die lokal vorhandene Spieldaten durchsucht, ihre Zusammenhänge zeigt und lesbare Assets direkt aus den Quellen als Vorschau öffnet.

## Was wir bauen

- Einen durchsuchbaren Katalog für Texte, Quests, Items, Kleidung, Kreaturen, NPCs, Blöcke, Karten, Generatoren, Modelle, Animationen, Grafiken, UI und Audio.
- Eine Detailansicht mit Herkunft, Build, Rohdaten einer lesbaren Quelle und Verweisen zwischen Assets, etwa Quest -> Belohnung -> Item oder Kreatur -> Ausrüstung -> Modell.
- Vorschauen für unterstützte Formate. Nicht auflösbare Referenzen und unbekannte Formate bleiben sichtbar statt aus dem Katalog zu verschwinden.
- Live-Modus heißt zunächst: Der Inspektor liest aus lokalen Dateien, lädt Vorschauen bei Auswahl und aktualisiert betroffene Einträge nach Dateiänderungen. Das funktioniert ohne laufenden Spielclient oder Server.

## Was unverändert bleibt

- Originalclient und Originaldaten bleiben unangetastet. Zuerst prüfen wir nur lesend; spätere Bearbeitung wäre separat, mit eigenen Projektdateien und ohne Änderungen am Original.
- Die lokale Simulation eines Servers ist eine getrennte, spätere Projektspur. Ziel ist Kompatibilität mit einem unveränderten Client. Ob die vorhandene Referenz diesen Anspruch erfüllt, ist nicht verifiziert.
- Keine Weitergabe von Client, Assets, extrahierten Inhalten oder geschützten Vorschauen ohne geklärte Rechte. Nichtkommerziell bedeutet nicht automatisch erlaubt.

## Erste Version

Der MVP enthält eine Kommandozeile und einen nativen Asset-Browser. Links stehen Kategorien und Suche; rechts findest du eine Vorschau, auflösbare Beziehungen und die Quelle. Quest- und Item-Beziehungen lassen sich als Datenschema lesen. Lose PNG-, JPEG- und WebP-Dateien aus der Installation werden in der Kategorie **Bilder** angezeigt. Die 16 BPC-Container werden nur inventarisiert. Deshalb sind die darin vermuteten Originalgrafiken noch nicht sichtbar. Quellen lassen sich manuell neu laden.

### Bauen und starten

Voraussetzung: aktuelles Rust stable mit Cargo. Auf Windows wird die MSVC-Toolchain mit den Visual Studio Build Tools (Desktopentwicklung mit C++) empfohlen. Auf Linux benötigt die Desktop-Version die üblichen X11-/Wayland- und OpenGL-Bibliotheken; für Ubuntu stehen die Pakete im [CI-Workflow](.github/workflows/ci.yml). Die CLI benötigt keine Desktop-Bibliotheken.

```sh
cargo build --locked
cargo build --locked --features desktop --bin skysaga-desktop
cargo run --locked --features desktop --bin skysaga-desktop
```

Im Fenster den eigenen Spielordner angeben (der Ordner, der `Client/` enthält). Für Quest-, NPC- und Item-Daten zusätzlich den lokalen C#-Referenzordner angeben, der `Bundled/` und `Servers/` enthält. Beide Quellen bleiben separat.

Unter **Quellen verwalten** kannst du zusätzlich einen lokalen Bildordner eintragen. Bei einem Datensatz zeigt der Inspektor ein Bild nur bei eindeutigem Match von Asset-Namen oder Schlüssel mit Dateiname bzw. Dateistamm an. Die Anzeige kennzeichnet das Bild als lokale Zuordnung; sie ändert keine Spieldateien.

Für die Kommandozeile, mit den Pfaden des lokalen Arbeitsordners als Beispiel:

```sh
cargo run --locked -- --original "game-data/SkySaga Alpha V10 b36731" --reference "ref-projects/skysaga-csharp"
cargo run --locked -- --original "game-data/SkySaga Alpha V10 b36731" --json
```

Die Beispielpfade sind in einem frischen Checkout nicht vorhanden. Dieses Repository enthält nur den Inspektor, selbst erstellte Testdaten und Dokumentation, keine Spielinstallation und keine Referenzprojekte. JSON-Ausgaben mit eingelesenen Spielinhalten lokal behalten.

Ohne Spielinstallation kannst du den Katalog mit der [synthetischen Demo](examples/demo/README.md) ausprobieren.

Die [Bestandsanalyse](docs/ANALYSE.md) dokumentiert Quellen und Formatgrenzen. Die [Arbeitsregeln](AGENTS.md) halten Umfang und Leitplanken fest.
