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

Der Inspektor zeigt Spielinhalte, keine allgemeine Dateiliste. Die CLI kann den technischen Dateibestand weiterhin ausgeben. Quellen lassen sich manuell neu laden.

- **Quests, Texte und Items:** Originale Questtexte, benötigte Gegenstände und mögliche Gegenstandsbelohnungen mit belegten Mengen. Eindeutig zugeordnete Original-Icons erscheinen in der Itemliste, im Itemdetail und in Questzeilen. Die Sprachwahl nutzt englischen Ersatz bei fehlendem Text. Unter **Texte** stehen die belegten Schlüssel und ihre Sprachfassungen.
- **Bilder:** Originale Pixel (BGRA und BC1/BC2/BC3) werden direkt aus den BPCs geladen. Die Liste zeigt Miniaturen und den belegten Schlüssel oder die Original-Ressourcen-ID. Die Filter **Icons** und **2D & UI** finden benannte Icons und Bilder mit nachgewiesenem UI-Bezug. Dazu kommen lose PNG-, JPEG- und WebP-Dateien.
- **Modelle und Animationen:** Räumliche Vorschau aus Voxelbelegung oder gemessener Begrenzungsbox sowie Informationen zu Animationsclips. Kein Originalmesh oder animiertes Rig.
- **UI:** UI-Layoutdaten werden zu Bildern mit eindeutig passenden Referenz-IDs verlinkt. Ohne belegte Sprite-Rechtecke wird noch kein Spielbildschirm nachgebaut. UI-Stile bleiben als Farben und Text lesbar.
- **Sounds:** Wwise-Ereignisse und Bankzuordnungen aus dem Katalog; frei vorliegende kompatible WAV-Dateien mit Wellenform und Wiedergabe.

Der Rust-Leser öffnet BPC v6 und lädt beim Start oder erneuten Laden Texte und Texturköpfe direkt aus der Installation. Bildpixel werden bei Auswahl dekodiert. Decoder für Originalmeshes und Originalsound fehlen noch. Details stehen in der [BPC-Formatdokumentation](docs/BPC-36731.md).

### Bauen und starten

Voraussetzung: aktuelles Rust stable mit Cargo. Auf Windows wird die MSVC-Toolchain mit den Visual Studio Build Tools (Desktopentwicklung mit C++) empfohlen. Auf Linux benötigt die Desktop-Version die üblichen X11-/Wayland- und OpenGL-Bibliotheken; für Ubuntu stehen die Pakete im [CI-Workflow](.github/workflows/ci.yml). Die CLI benötigt keine Desktop-Bibliotheken.

```sh
cargo build --locked
cargo build --locked --features desktop --bin skysaga-desktop
cargo run --locked --features desktop --bin skysaga-desktop
```

Im Fenster den eigenen Spielordner angeben (der Ordner, der `Client/` enthält). Für Quest-, NPC- und Item-Daten zusätzlich den lokalen C#-Referenzordner angeben, der `Bundled/` und `Servers/` enthält. Beide Quellen bleiben separat.

Unter **Quellen verwalten** kannst du einen zusätzlich freigegebenen, flachen Medienordner mit Bildern und WAVs eintragen. Ein eindeutiges Bild mit passendem Asset-Namen wird außerdem als lokale Zuordnung am Datensatz gezeigt. Eigene Übersetzungen funktionieren über eine flache JSON-Datei (Schlüssel auf Text) und die Auswahl **Eigene Übersetzung**. Questschlüssel stehen unter **Quelle & JSON**. Für Items sind `item:<Ressourcen-ID>` und `item-description:<Ressourcen-ID>` vorgesehen. Das ist ein Inspektorformat, kein Originalformat. Ein vollständig erfundenes Beispiel findest du in der [Demo](examples/demo/README.md).

Für die Kommandozeile, mit den Pfaden des lokalen Arbeitsordners als Beispiel:

```sh
cargo run --locked -- --original "game-data/SkySaga Alpha V10 b36731" --reference "ref-projects/skysaga-csharp"
cargo run --locked -- --original "game-data/SkySaga Alpha V10 b36731" --json
```

Die Beispielpfade sind in einem frischen Checkout nicht vorhanden. Dieses Repository enthält nur den Inspektor, selbst erstellte Testdaten und Dokumentation, keine Spielinstallation und keine Referenzprojekte. JSON-Ausgaben mit eingelesenen Spielinhalten lokal behalten.

Ohne Spielinstallation kannst du den Katalog mit der [synthetischen Demo](examples/demo/README.md) ausprobieren.

Die [Bestandsanalyse](docs/ANALYSE.md) dokumentiert Quellen und Formatgrenzen. Die [Arbeitsregeln](AGENTS.md) halten Umfang und Leitplanken fest.
