# SkySaga: Bestandsanalyse und technischer Plan

Die folgende Bestandsaufnahme beschreibt den Ausgangspunkt. Neuere, direkt an Build 36731 geprüfte Befunde stehen in [BPC und Sprachtabellen](BPC-36731.md).

## Ergebnis in Kürze

Für Alpha 10 Build 36731 liegen zwei unterschiedliche Datenwege vor: der Originalclient mit großen Ressourcencontainern und bereits lesbare, buildbezogene Daten in den mitgelieferten Referenzprojekten. Wir können einen nützlichen Katalog für Spieldefinitionen aufbauen, ohne auf einen Decoder für die Originalcontainer warten zu müssen. Ein Eintrag aus einer Referenztabelle ist aber kein Nachweis, dass wir das dazugehörige Originalmodell, Bild oder Audio bereits laden können.

## Lokal vorgefunden

| Quelle | Befund |
| --- | --- |
| `game-data/SkySaga Alpha V10 b36731/` | 38 reguläre Dateien, zusammen 1.755.975.437 Byte. Build 36731 steht in `Client/version.txt` (lokal: `game-data/SkySaga Alpha V10 b36731/Client/version.txt`). |
| `Client/Data/` | 16 Dateien `ResBank_0000.bpc` bis `ResBank_0015.bpc`, zusammen 1.690.839.780 Byte. BPC-Inhalte, interne Indexstruktur und Schutzstatus sind in dieser Analyse nicht verifiziert. |
| Übrige Originaldateien | Launcher und Client, Bibliotheken, Versionsdatei, Konfiguration und Logs. Keine losen Spielmodelle, Texturen, Sounddateien oder JSON-Assettabellen in dieser Installation gefunden. |
| `ref-projects/skysaga-csharp` | C#-Serveremulator, aktives Ziel laut README (lokal: `ref-projects/skysaga-csharp/README.md`) Alpha 10.6.6 / 36731; Beta 1 / 38328 nur Referenz. Server und Client wurden nicht gestartet. Code laut README MIT, abgeleitete Spieldaten ausdrücklich nicht dadurch lizenziert. |
| `ref-projects/skysaga-csharp.wiki` | Dokumentation zu Terrain (lokal: `ref-projects/skysaga-csharp.wiki/Terrain-Generation.md`), Questketten (lokal: `ref-projects/skysaga-csharp.wiki/Quest-Chains.md`), Items (lokal: `ref-projects/skysaga-csharp.wiki/Items.md`) und Kreaturen (lokal: `ref-projects/skysaga-csharp.wiki/Creature-AI.md`). Dient als Orientierung, nicht als Beleg für Originaldateiformate. |
| `ref-projects/skysaga-skyedit` | Browserbasierter Voxel-Editor mit aus dem Server abgeleiteten Tabellen für Build 36731. Laut README (lokal: `ref-projects/skysaga-skyedit/README.md`) linkshändiges Koordinatensystem; Code in der Regel GPLv3, Nicht-Code-Assets separat lizenziert. Referenz für Ansichten und Koordinaten, keine Codeübernahme geplant. |

## Asset-Landkarte

Die C#-Referenz trennt buildbezogene Dateien in `Bundled/36731/` von abgeleiteten Tabellen unter `Servers/Alpha10/SkySaga.Game/Data/`. Die Pfade bleiben getrennte Quellen im Katalog. Die Bundle-Beschreibung (lokal: `ref-projects/skysaga-csharp/Bundled/README.md`) erklärt die vorgesehenen Datenrollen.

| Assetklasse | Einstieg | Vorschau und offene Fragen |
| --- | --- | --- |
| Texte und UI | `UIStyles.json`, Textwerte und Kennungen aus GeoData und Referenztabellen | Klartext und Textschlüssel anzeigen. Sprachdateien, Vollständigkeit der Übersetzungen, Fonts und UI-Grafiken separat nachweisen. |
| Quests, Händler und Belohnungen | `GeoData.json`, `Tools/maps/make_adventure_quests.py`, `make_quest_vendors.py`, Quest-Wiki | Ziele, Belohnungen und Abhängigkeiten. Quelle pro Feld ausweisen: Originaldefinition oder Serverableitung. |
| Level, Biome und Voxel | `GeoData.json`, `WorldMap.json`, `w_Trees.d`, `Tools/maps/make_terrain.py`, `make_map_specs.py`, Skyedit | Erst Parameter und referenzierte Blöcke zeigen. Eine Seed-Vorschau wäre zunächst eine eigene Visualisierung; Übereinstimmung mit dem Originalgenerator gesondert prüfen. |
| Kreaturen, Gegner, Ausrüstung und Kleidung | `Entities.json`, GeoData, `make_creature_ai.py`, `make_creature_loadouts.py`, `make_customisations.py`, `make_item_entities.py` | Definitionen, Komponenten, Ausrüstung und Zahlenwerte anzeigen. Verweise auf Modelle oder Varianten nicht mit vorhandenen Vorschauen verwechseln. |
| Modelle, Animationen und Materialien | `Tools/maps/make_joined_models.py` als Einstieg für abgeleitete Modellbezüge | Mesh, Rig, Clips, Material und Textur erst nach Beleg einer zugänglichen Quelle anzeigen. glTF als synthetisches Vorschauformat prüfen, nicht als Originalformat annehmen. |
| Texturen, Icons, Grafiken und Effekte | UI-Stile und Entity-/Materialverweise, soweit lesbar | PNG als synthetisches Vorschauformat. Originalformate und referenzierte Bilddateien sind noch nicht verifiziert. |
| Audio und Musik | `WWiseCatalogue.json` laut Bundle-Beschreibung mit Bankpfaden und Sound-Zuordnungen; `Tools/AudioExtractor/` als Referenz | Soundereignis, Bank und ID sind von der Audiodatei zu unterscheiden. Keine Originalwiedergabe verifiziert. Vorschau zunächst mit synthetischem WAV prüfen. |
| Sonstige Definitionen | Rezepte, Loot, Jobs und Emotes in GeoData und Generatoren unter `Tools/maps/` | Auch unbekannte Tabellen auflisten; erst nach Feldbeleg einen fachlichen Typ vergeben. |

### Konkrete Einstiegspunkte

- GeoData: Entitätszuordnung (lokal: `ref-projects/skysaga-csharp/Bundled/36731/GeoData.json#L294155-L294165`) enthält `ExportedEntityInfos` mit Namen und Verweisen auf `Mesh` und `AnimSet`. GeoData: Lagerfeuer (lokal: `ref-projects/skysaga-csharp/Bundled/36731/GeoData.json#L311089-L311139`) enthält Bounds und vier belegte Voxelfelder für `o_devi_Camp_Fire`. Daraus lässt sich eine klar gekennzeichnete Metadaten-Vorschau zeichnen, noch kein Originalmesh.
- Entities (lokal: `ref-projects/skysaga-csharp/Bundled/36731/Entities.json#L1-L20`) und die separate serverseitige `Entities.json` nicht als austauschbar behandeln. Der Editor-Datengenerator (lokal: `ref-projects/skysaga-csharp/Tools/maps/make_editor_data.py#L27-L81`) kombiniert mehrere Eingaben. Skyedits GeoData-Parser (lokal: `ref-projects/skysaga-skyedit/tools/geodataParser.ts#L434-L473`) verarbeitet lesbares JSON, keine Clientcontainer.
- Wwise-Bankliste (lokal: `ref-projects/skysaga-csharp/Bundled/36731/WWiseCatalogue.json#L1-L10`) und Soundkatalog (lokal: `ref-projects/skysaga-csharp/Bundled/36731/WWiseCatalogue.json#L70-L81`) sind schon getrennt auswertbar. Der AudioExtractor (lokal: `ref-projects/skysaga-csharp/Tools/AudioExtractor/Program.cs#L110-L164`) ist eine Referenz für lose, ungeschützte BNK-Dateien und schreibt WEM-Dateien. Er ist kein BPC-Parser und kein Audiodecoder. In den geprüften Referenzen wurde kein entsprechender BNK-/WEM-Payload gefunden.
- Der lokale Wiki-Checkout enthält keine eigene Lizenzdatei im Wurzelverzeichnis. Verlinken statt Passagen übernehmen.

## Rust-Plan

1. **Quellen erfassen.** Ein CLI erhält Original- und optionale Referenzpfade getrennt. Es inventarisiert Dateien, erkennt Build 36731 und erfasst die BPCs zunächst als Container ohne gelesene Einträge. Keine stillschweigende Vermischung mehrerer Builds.
2. **Katalog aufbauen.** Pro Asset: Build, Quelltyp, Datei, stabiler Schlüssel, Typ, Leserstatus und Verweise. Status getrennt erfassen: inventarisiert, Metadaten gelesen, Vorschau möglich, unbekannt oder Lesefehler. Nicht auflösbare und mehrdeutige Verweise anzeigen. Für den ersten Schnitt reicht ein Speicherindex; SQLite erst bei Bedarf testen.
3. **Ersten durchgehenden Ausschnitt liefern.** Quest, beteiligte NPCs und Belohnungs-Items aus lesbaren Daten verknüpfen, soweit belegt. Suche und Detailansicht zeigen die Quelle und auf Wunsch den rohen Datensatz. Wenn die Kette lückenhaft bleibt, fehlt der Join sichtbar statt erfunden zu werden.
4. **Live-Modus und Desktopansicht.** Änderungsereignisse bündeln, nur betroffene Quellen neu einlesen, Katalog atomar aktualisieren und manuelles Neuladen anbieten. Beibehalten der Auswahl bei stabiler ID. Für die Oberfläche `egui`/`eframe` als Kandidat prüfen; 3D-Vorschau erst nach einem kleinen Prototyp entscheiden.
5. **Medienpfade ergänzen.** Zuerst mit synthetischen PNG-, glTF- und WAV-Dateien testen. Danach nachweislich zugängliche Spielmedien je Format anbinden. Vorschauen begrenzen, bedarfsgerecht nachladen und lokale Caches außerhalb der Originaldaten ablegen.

Abnahme des ersten Ausschnitts: Der Katalog findet die 16 Container und kennzeichnet sie ohne Decoder; er zeigt mindestens eine belegte Quest-Verweiskette aus den Referenzdaten. Ein synthetischer Test deckt Aktualisierung, fehlende Referenzen und fehlerhafte Eingaben ab. Weder Client noch Server müssen dafür laufen, und an den Eingaben wird nichts geändert.

## Werkzeuge und REA

- Python 3.14.10, `file` 5.48, `ffprobe` 9.0.2 und Git sind vorhanden. Rust und Cargo 1.100.1 sind unter `~/.cargo/bin` vorhanden, aber nicht im PATH der verwendeten Shell. Für die Analyse war keine zusätzliche Installation nötig.
- [REA](https://github.com/morluto/rea) und der veröffentlichte [Skill](https://skills.sh/morluto/rea/reverse-engineer-anything) wurden als Methodik geprüft. Der Skill ist in der laufenden Sitzung nicht registriert. Seine öffentlich sichtbare Anleitung empfiehlt, normale Quellwerkzeuge für Quellanalysen zu verwenden und REA erst bei einer konkreten Binär- oder Laufzeitfrage zuzuschalten. Hier wurden keine REA-Provider installiert oder ausgeführt.
- [REA](https://github.com/morluto/rea) wird über `npx rea-agents` für die Mesh-Payload-Anzeige verwendet. Die Methodikwahl erfolgte unabhängig von der veröffentlichten Anleitung; für die zlib-Datenpfade reichten Python und Rust.
- Vor einem weiteren Tool-Setup erst die konkrete Formatfrage, zulässige Datenquelle, benötigte Version und Lizenz festhalten. Inventur, Tabellenanalyse und Vorschau mit Testdateien brauchen keinen Debugger und keinen gestarteten Spielclient.

## Offene Entscheidungen

- Welche Quellen dürfen wir lokal verwenden und was darf später öffentlich dokumentiert oder gezeigt werden? Für die Veröffentlichung zuerst Rechte und Lizenzen separat klären.
- Gibt es für BPC ein belegtes Format oder eine dokumentierte zulässige Quelle? Bis dahin bleiben die Container im Katalog sichtbar, aber inhaltlich ungeprüft.
- Wo liegen Originaltexte pro Sprache, Modelle, Animationen, Texturen und Audio tatsächlich? Welche Daten sind im Client, welche nur in Referenzen oder erst durch Serverlogik verfügbar?
- Kann der lokale Server mit einem unveränderten Client betrieben werden? Nicht verifiziert und keine Voraussetzung für den Editor.
