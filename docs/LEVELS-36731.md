# Levels und Vorlagen in SkySaga 36731

**Was lässt sich ohne Server laden?** In den Originalbanken liegen Voxeloberflächen, Umgebungsprofile, Objektvorlagen und Regeln für deren Verteilung. Ein Beispiel ist die Auswahl von Blumengruppen auf Gras im Wald. Für die Form der Insel, die Belegung ihrer Chunks und die Anordnung der Dungeon-Räume fehlt in dieser Installation ein vergleichbarer Nachweis.

**Welche Prefabs gibt es?** Das Spiel kennzeichnet ganze Objektsektoren als Vorlagen. Darunter sind Brückenteile, Türen, Kristalle, Truhen und Portale. Eine fertige Brücke aus Voxeln oder eine komplette Insel lässt sich aus dieser Kennzeichnung allein nicht ableiten. Die C#-Referenz enthält zusätzlich eigene Gebäude mit Blockkoordinaten.

## Direkt aus der Installation lesen

```sh
cargo run --locked -- bpc-levels "game-data/SkySaga Alpha V10 b36731" > target/levels.json
SKYSAGA_TEST_ORIGINAL="game-data/SkySaga Alpha V10 b36731" cargo test --locked --test original_levels -- --ignored --nocapture
```

Der [Rust-Leser](../src/catalog/levels/mod.rs) akzeptiert auch den Ordner `Client`. Er prüft die erste Zeile von `Client/version.txt`, öffnet die 16 Indizes und liest ausgewählte Schemata, Sektoren und Materialien der Typen 10, 39 und 16. Bei möglichen Panoramen prüft er den Texturkopf von Typ 0. Er arbeitet ohne Referenzordner und verändert den normalen Katalogstart nicht. Der [optionale Test](../tests/original_levels.rs) dekodiert zusätzlich die verknüpften Oberflächen, Icons, Panoramen, Himmelstexturen und Farbtabellen. Die JSON-Ausgabe mit Originaldaten bleibt lokal.

Für eine einzelne Frage genügt zum Beispiel diese Abfrage in Python. Sie zeigt die Regeln für Gras mit den nach Biomen getrennten Aktionen.

```python
import json
from pathlib import Path

report = json.loads(Path("target/levels.json").read_bytes())
print(report["diagnostics"])
for group in report["scatter"]["m_initialPlacement"]:
    if group["voxel"]["candidate"] == "Grass":
        print(json.dumps(group, indent=2))
```

Alle folgenden Bankangaben beziehen sich auf `game-data/SkySaga Alpha V10 b36731/Client/Data/ResBank_NNNN.bpc`. Zum Beispiel bedeutet `0015/6944` die nullbasierte Indexzeile 6944 in `ResBank_0015.bpc`. In JSON stehen diese Paare als Zahlen in `sources` und `rows`. Ein `offset` in den Weltdefinitionen zählt Bytes ab Beginn des dekomprimierten Eintrags `0001/3915`. Der [Containeraufbau](BPC-36731.md) ist separat beschrieben.

## Begehbare Rekonstruktion im Level Explorer

```sh
SKYSAGA_SELECT=levels cargo run --release --locked --features desktop --bin skysaga-desktop -- "game-data/SkySaga Alpha V10 b36731"
SKYSAGA_TEST_ORIGINAL="$PWD/game-data/SkySaga Alpha V10 b36731" cargo test --release --locked --features desktop --bin skysaga-desktop original_level -- --ignored
```

**Vorlage und Bauplan.** In `0001/3915` bei Byte 475169 verweist `m_teleporterCubemap` des Waldprofils auf `0001/352`. Die sechs Bilder zeigen die Umgebung aus einer festen Position. Sie liefern keine Tiefenwerte und keine Blöcke hinter den sichtbaren Flächen. Der [Bauplan](../src/bin/inspector/levels/world.rs) legt Gelände, Burg, Lager und Standorte von Hand fest. Für den Himmel verwendet die Vorschau Ausschnitte des Panoramas. Die Kamera bewegt sich in der aufgebauten Geometrie. Die [Bedienung](../README.md#level-explorer) umfasst Gehen, Fliegen und Sprünge zu einzelnen Figuren.

**Blockform und Maßstab.** Bei `Voxel_Grass_Lime` in `0001/3915` ab Byte 691834 hat `m_placedProp` den Wert `0x00000000`. Eine Zuordnung zu einem allgemeinen Blockmodell ist hier offen. Der [Geometrieaufbau](../src/bin/inspector/levels/voxel.rs) verwendet daher das Modell `o_scen_CrumbleVoxel` aus `0013/5264` als Näherung. Er prüft 24 Punkte, 36 Indizes und sechs Seiten, verbindet gemeinsame Ecken und lässt verdeckte Seiten aus. Eine Rasterkante entspricht einer Modelleinheit. Die Figuren, Gegenstände und Flaggen behalten ihren Modellmaßstab.

**Oberflächen.** Die Farbpaare A und B für `Voxel_Grass_Lime` stehen in `m_topColourMap` und `m_topColourMapB` bei `0000/2618` und `0000/2619`, seitlich bei `0000/2625` und `0000/2626`, unten bei `0000/3452` und `0000/3451`. Normalen und Glanz folgen den jeweiligen Verweisen derselben Definition. Alle 417 geprüften Karten der 136 Voxel mit `m_addTexturesToAtlas` haben paarweise identische 16 Pixel breite Streifen an gegenüberliegenden Rändern. Nach der Prüfung nutzt die Vorschau für die Wiederholung den Bildkern mit acht Pixeln Abstand zu jeder Kante. Die Einzelansicht zeigt die volle Textur.

**Kanten und Übergänge.** Über `ChunkSpawner.m_solidVoxelMaterial` führt die Variante `.ultra` zu `0001/1615`. Der [Materialleser](../src/catalog/levels/chunk.rs) findet dort `ambientOcclusionAtlas` in `0001/10494`, `edgeNormalAtlas` in `0001/10498`, `blendNoisemap` in `0001/10487` und `cEdgeHighlightRange` mit den Grenzen 25 und 30. Die [Zuordnung der Kacheln](../src/bin/inspector/levels/voxel_atlas.rs) ist aus dem Atlas und der Belegung der acht Nachbarfelder abgeleitet. Die Ausrichtung der Texturen und ihre Mischung orientieren sich an den statisch untersuchten Einträgen `0001/6141` und `0001/1687`.

**Modelle und Bewegungen.** Der [Explorer](../src/bin/inspector/levels/source.rs) nutzt den vorhandenen Modellkatalog und die Bauteile, Befestigungspunkte und Animationssätze der Modellvorschau. `HUB_NPC_FabricShop`, `HUB_NPC_Explorer` und `Flag_A` liefern Vorlagen. Die Flagge `o_scst_flag_a` aus `0011/685` spielt `flag_active` ab. Auch Wolf und Skelett verwenden Originalbewegungen. Auswahl, Startorte und Laufweg des Wolfs sind Entscheidungen der Vorschau. Die [Pflanzenverteilung](../src/bin/inspector/levels/scatter.rs) liest die beiden Aktionen `PlaceFreely` und `PlaceClumpsFreely` aus `0015/6944`. Raster, Reihenfolge und Anzahl der Versuche sind angenähert.

**Baumteile.** Das Manifest `0011/2807` nennt unter anderem `o_tree_base_A` und `o_tree_mid_Str`. Die zugehörigen Vertexpuffer in `0011/2332` und `0011/2146` enthalten Positionen, Normalen, Tangenten und UVs. Die Farbtextur `t_tree_Forest_c` liegt in `0011/2833`. Ein passender Originalindex für die Dreiecke ließ sich in den 16 Banken nicht bestätigen. Die [Oberflächen](../src/bin/inspector/levels/surface.rs) und die Anordnung der Teile sind rekonstruiert. Der Modellkatalog kennzeichnet diese Daten weiter als Punktwolken.

**Materialwahl und Licht.** `SectorMaterials` in `0010/7865` enthält 563 Materialdefinitionen mit 261 verschiedenen Farbtabellen über `m_colourLUTTexture`. Für 485 der 1.029 direkten Mesh-Verknüpfungen ist `MaterialInfo` belegt. Bei neutralen oder unbelegten Plätzen wählt die [Vorschau](../src/bin/inspector/levels/palette.rs) passende Materialien aus dem Archiv. Das Tagesprofil `TOD_Forest_Default_Island_Day` in `0001/3915` ab Byte 241569 verweist auf `m_ambientLUT` in `0001/293`, `m_colourGradeLUTDay` in `0001/10532` und `Fog_Default_Settings`. Der Explorer wählt den hellsten Stützpunkt bei `m_timeOfDay = 0.47`. Sonnenrichtung, Schatten und Belichtung sind Annäherungen des eigenen Renderers.

## Originalbefund zu Vorlagen

Lokal bestätigt. In `0001/8744` beschreibt Typ 10 die Klasse `ResourceSector`. Das Feld `m_allNodesAreTemplates` hat den Schlüssel `0xdc5c8cad`. In den ausführlichen Meandros-Dokumenten von Typ 39 ist das ein auslesbarer Schalter. In der Ausgabe bedeutet `null`, dass kein bestätigter Schalter vorliegt. Die Werte `false` und `true` sind davon verschieden.

| Dokument | Sektoren mit gesetztem Schalter | Direkte Mesh-Verknüpfungen | Beispiele |
| --- | ---: | ---: | --- |
| `0010/3594` | 1 | 419 | `SectorDevices` mit Toren, Portalobjekten und Truhen |
| `0011/2805` | 75 | 558 | `SectorMine`, `SectorRoof`, `SectorCaveProps`, `SectorSocialHub` |
| `0015/6944` | 1 | 52 | `SectorScatter` mit Gras, Blumen, Pilzen, Schnee und Kristallen |

In diesen drei Dokumenten führen 1.029 direkte Verknüpfungen zu 772 verschiedenen Actor-IDs. Jede hat genau einen Indexeintrag vom Typ 1. Das zählt weder alle Knoten des Spiels noch die Zahl vollständiger Gebäude. Der Leser fordert eine passende Instanz-ID im Kopf, den unmittelbaren Besitzer und die zum Modellnamen passende CRC64. Verschachtelte Objekte ohne diesen Nachweis fehlen in dieser Liste.

- `Bridge_Slats_A` in `SectorCornice_FloorProps` führt über `o_scst_bridge_slats_a` zu `0013/802`.
- `QUEST_NPC_Arctic_Mastery_04_Portal` führt zu `0010/7461`. Der gleichnamige Eintrag der Referenz in `JobChallenges[AQ_Arctic_Mastery_04_Step_02].MapGenerationData.RequiredFeatures[].Feature` ist ein unabhängiger Hinweis auf die Nutzung. Eine Position im Abenteuer steht damit noch nicht fest.
- `editor_transform` gibt Position, Skalierung und Rotation im Quelldokument wieder. `bounds_raw` enthält die beiden folgenden Grenzvektoren. Diese Werte dürfen nicht ungeprüft als Weltkoordinaten einer erzeugten Insel verwendet werden.

**Wichtige Gegenprobe.** Die 108.453 Byte aus `0015/6944` stimmen vollständig mit `ref-projects/skysaga-csharp/Servers/Alpha10/SkySaga.Game/Data/WorldScene.meandros.txt` überein. Das lokale Manifest `0015/86` nennt den Eintrag `w_ScatterAssets.d`. Der Sektor enthält die 52 Meshvorlagen und den Regelknoten `ScatterAssetDefinitions`. Der C#-Versuchsleser `Managers/World/MeandrosSceneLoader.cs` verschiebt Koordinaten, setzt Y auf 1 und ergänzt selbst einen Boden. In `WorldManager.InitializeWorld` ist dieser Pfad mit `meandrosEnabled = false` abgeschaltet. Die Datei ist daher kein Beleg für eine ausgelieferte Startinsel.

## Wie die Platzierung beschrieben ist

Lokal bestätigt. Im selben Dokument beginnt `ScatterAssetRuleList` mit zwei Listen. Die Feldnamen stammen aus `0000/3576`, `0004/2510` und `0003/2574`. Der [Decoder](../src/catalog/levels/scatter.rs) erhält auch leere Listen und die Reihenfolge der Aktionen.

| Feld | Voxelgruppen | Aktionen einschließlich Biomlisten |
| --- | ---: | ---: |
| `m_initialPlacement` | 19 | 57 |
| `m_dynamicPlacement` | 7 | 27 |

Die erste Liste hat neun biomabhängige Unterlisten für die Namenskandidaten Forest, Jungle, Desert und Mountain. Bei Tree und Mountain ist die Unterliste leer. Die dynamische Liste enthält Hexapus, Honey, Magma, Soap, Mud, Glowing_Crystal und Glowing_Mushroom. Welche Ereignisse die dynamische Platzierung auslösen und ob Biomregeln die Standardliste ersetzen, bleibt offen.

### Ein vollständig verfolgtes Beispiel

1. `m_sharedVoxelDataName = 0x2cf64208` passt zu Grass. `m_biomeName = 0x960d126c` passt zu Forest. Die Bezeichnungen sind aus den originalen Namen `Voxel_Grass_Green` und `Forest_Fog_Data` abgeleitet und per CRC32 geprüft. Die Ausgabe behält die Rohwerte und nennt solche Ableitungen `candidate`.
2. Der erste der vier Einträge dieser Kombination gehört zur Klasse `faGame_ScatterAsset_PlaceClumpsFreely`. Der Schemaeintrag `0015/8185` liefert die Feldfolge. `m_spawnProbability` ist 0,03 und `m_alternateMeshProbability` ist 0,3. `m_minObjectsPerClump` und `m_maxObjectsPerClump` begrenzen die Gruppe auf 4 bis 8 Objekte. Für den Radius stehen 2 und 3.
3. `m_meshCRC = 0xa5249a3b` führt zu `Scatter_Flower_A`, Modell `o_sctr_flower_a`, Actor `0015/7186`. Die Alternative `0xa867bce2` führt zu `Scatter_Flower_B` und `0015/7292`.
4. Die übrigen Einträge betreffen Kanten, Wände und freie Platzierung. Der Ausdruck 0,03 darf ohne Kenntnis der Anzahl und Verteilung der Versuche nicht als drei Blumen je hundert Blöcke gelesen werden.

| Klasse nach dem Präfix `faGame_ScatterAsset_` | Typ 10 in Bank 0015 | Anfang | Dynamisch |
| --- | ---: | ---: | ---: |
| ThrowEdgeOut | 8176 | 7 | 0 |
| PlaceFreely | 8179 | 10 | 11 |
| PlaceOnLedges | 8181 | 6 | 0 |
| ThrowDown | 8183 | 27 | 0 |
| PlaceClumpsFreely | 8185 | 4 | 0 |
| PlaceOnExposedSides | 8187 | 1 | 3 |
| PlaceAgainstWalls | 8189 | 2 | 0 |
| `faGame_ScatterEffect_VoxelCentre` | 8191 | 0 | 6 |
| PlaceUnderneath | 8193 | 0 | 6 |
| SimpleReplace | 8195 | 0 | 1 |

Bei `ThrowEdgeOut` führt `m_meshList` über `MeshSwapDefinition.m_templateNode` zu alternativen Vorlagen. Das Schema steht in `0000/362`. Die sechs Effektverweise führen in das Effektdokument `0002/2869`. Ein Feld für die Ausführungsreihenfolge ist nicht gesichert. `order_raw` bleibt ein Rohwert.

## Voxel, Himmel und Minikarten

Lokal bestätigt in `0001/3915`. Der Leser wertet die ausführliche Variante aus. `0001/3913` enthält dieselben Sektornamen in einer zweiten Variante und wird nicht zusätzlich gezählt.

| Inhalt | Beleg und Ergebnis |
| --- | --- |
| `SectorVoxels` | 149 benannte `VoxelDefinition`-Komponenten. Schema `0001/8769` mit 46 Felddeskriptoren. Darunter sind Oberflächenfarben, Normalen, Glanz, Texturvarianten, Transparenz und Ton. |
| `WorldDefinitionList.m_biomeList` | 170 `BiomeDefinition`-Einträge. Schemata `0001/1267` und `0001/1263`. Die Verweise auf Himmel, Wolken, Tageszeit und Umgebungseffekte sind für jeden Eintrag namentlich auflösbar. Diese Einträge beschreiben Umgebungskombinationen. Aus der Anzahl folgt keine Zahl spielbarer Biome. |
| `TimeOfDayData` | 47 Profile mit 411 `TimeOfDayParameters`-Einträgen, darunter Nebeldichte, Sonne, Mond und Umgebungslicht. Schemata `0007/1149` und `0002/231`. Die 170 Umgebungseinträge nutzen 41 der Profile. |
| `UIMiniMapManager` | Fünf Konfigurationen für die Minikarte mit Schaltern für Sichtnebel, Meer und geschlossene Räume. Schema `0001/8746`. Die Schalter beschreiben die Darstellung und liefern kein Höhenraster. |
| `ChunkSpawner` und `ChunkSpawner_LowQuality` | Schema `0001/8742` beschreibt Materialien, unter anderem für feste Blöcke, Wasser, Schatten und Grundgestein. Kein Seed oder Höhenalgorithmus in diesen beiden Komponenten. |
| `SectorModelEditor` | Steuerungsnamen für Laden, Speichern, Rückgängig und Luftblöcke sowie `SpawnPoint` und Pfeilobjekte. Hinweise auf Editorwerkzeuge. Kein Beleg, dass der Editor im installierten Build benutzbar ist. |

**Ein Voxel mit drei Oberflächen.** Bei Byte 687561 steht die Komponente von `Voxel_Grass_Green`. `m_simpleSurfaceColour` enthält die vier Werte 14, 106, 70, 255. `m_topColourMap` verweist auf `0000/3483`, `m_sideColourMap` auf `0000/2620` und `m_bottomColourMap` auf `0000/3452`. Das untere Bild ist zugleich die Oberseite von `Voxel_Dirt`. Bei 119 Einträgen gilt `m_useTopTexturesForAllSides`. Die übrigen 30 haben eigene seitliche und untere Verweise. Alle 149 verweisen über `m_icon` auf dieselbe ID. Als Vorschau eignen sich daher die tatsächlichen Flächentexturen. Der lokale Test hat die 151 verschiedenen referenzierten Farb- und Iconressourcen einschließlich ihrer Mip-Ketten dekodiert.

**Eine Waldumgebung.** Bei Byte 475169 verweist der Eintrag mit `m_name = 0xa4447ece` auf `skydome_Forest_Default_Island_Day`, `clouds_Forest_Default_Island_Day`, `TOD_Forest_Default_Island_Day` und `Default_EnvEffectsData`. Das Tagesprofil enthält zehn Stützstellen. Der genaue Name hinter `m_name` bleibt offen.

**Keine Block-ID aus der Zeilennummer ableiten.** In der Referenz `Bundled/36731/GeoData.json` hat `Voxels[Dirt]` den `Index` 17 und den `VoxelIndex` 0. Die Komponente von `Voxel_Dirt` steht im ausgelesenen Array an Position 25. Bei `Grass_Green` lauten die drei Werte 47, 81 und 47. Nur 145 der 149 Namen entsprechen nach Entfernen von `Voxel_` exakt einem der 147 Referenznamen. Der Leser erfindet daher keine Zuordnung von Chunk-Bytes zu Modellen.

## Binärformat und Nachweisgrenzen

[Typ 10](../src/catalog/levels/format.rs) enthält in den untersuchten vollständigen Schemata Little-Endian-Felder. Bei `0x14` steht die Länge, bei `0x18` der Deskriptoranfang und bei `0x28` der Beginn des Zeichenkettenbereichs. Bei `0x34` folgt die CRC32 des Klassennamens, bei `0x38` der beobachtete Wert `0x5bfe4fe0` und bei `0x3c` der mit dem Komponentenblock verglichene Schemaschlüssel. Bei `0x40` steht die Feldanzahl als u16. Die 48 Byte langen Deskriptoren beginnen bei `0x50`. Relativ dazu liegen bei +8 die Feld-CRC, bei +20 der Typcode und bei +32 der absolute Namensoffset. Bei den Scatter-Aktionen ist der Klassenname über +24 des ersten Deskriptors lesbar. Die CRC benutzt kleingeschriebene ASCII-Namen und Startwert 0.

In Typ 39 liegen Meandros-Dokumente mit Kennung 227. Die ausgewertete Variante trägt nach der Exportzeile den Wert 1. In den geprüften Komponenten folgen auf Name und Variante zwei IDs, Schemaschlüssel und Länge. Diese Länge zählt Tokens einschließlich des abschließenden `-1`. Ein Feld besteht aus Wertanzahl, Feld-CRC und den Werten. Die Feld-CRC zählt nicht zur Wertanzahl. Leerzeichen in Anführungszeichen trennen keine Tokens. Ein unbekanntes Aktionsschema bleibt als Schlüssel erhalten. Für zusammengesetzte Felder ohne eigenen Decoder ist teils nur `declared_count` verfügbar.

### Was die Vollsuche aussagt

- Statische Untersuchung der 16 Banken. 120.762 Einträge mit vom BPC-Leser akzeptierten Modi wurden einzeln gelesen. Vier Datensätze mit Flags `0x30012`, 13 mit `0x80029` und die 16 Selbstverweise der Indizes wurden nicht als reguläre Nutzdaten interpretiert. Zusätzlich wurden bei Typ 41 erkennbare normale zlib-Anfänge stichprobenartig auf eingebettete Inhalte geprüft. Diese Untersuchung ist getrennt von der gezielten CLI-Abfrage.
- Als Suchhinweise dienten alle 132 Namen aus `DungeonPieceSpecs`, 29 aus `DungeonSpecs`, 78 aus `MapSpecs` und 269 aus `SharedLandmarkDatas` der Referenz. In den gelesenen BPC-Nutzdaten gab es für diese vier Gruppen keine wörtlichen Treffer in ASCII oder UTF-16 LE, auch bei ignorierter ASCII-Großschreibung. Die CRC64 der kleingeschriebenen Namen ohne Zusätze traf keine Ressourcen-ID im Index. Als Gegenprobe traf `w_ScatterAssets.d` seine ID. Andere Benennungen, rein numerische Zuordnungen oder aufgeteilte Daten sind damit nicht ausgeschlossen.
- `w_Trees.d` steht im Manifest `0011/2807`. Kein geprüfter Typ-39-Eintrag war bytegleich mit der gleichnamigen Datei im Referenzbundle. Ein Manifestname allein genügt nicht zum Laden. Die Suche nach `Adventure_Terrain`, `TerrainGenerators`, `DungeonPieceSpecs`, `mapSizeChunks` und `GeoData.json` ergab auch in der statisch gelesenen `Client/SkySaga.exe` keinen entsprechenden Klartext. Der Schutzstatus der ausführbaren Datei ist ungeklärt. Kein Start, kein Speicherabzug, kein Eingriff in Schutzmechanismen.
- Das Ergebnis ist auf diese Installation und die genannten Darstellungen begrenzt. Es belegt weder das Fehlen eines Generators in jedem Client noch die historische Verteilung aller Rechenschritte zwischen Client und Server.

## Hinweise aus älteren Binärdateien

Direkt gelesen, aber aus **anderen Builds** im Referenzordner `ref-projects/skysaga-csharp/Bundled/`. Die normalen zlib-Daten für GeoData beginnen in `10414/data.pc` bei Byte 30704 und in `20015/data.pc` bei Byte 50288. In beiden Dateien steht bei `0x1b0` der Start in Einheiten von 16 Byte, bei `0x1b8` die dekomprimierte und bei `0x1bc` die gespeicherte Länge. Das ergibt 79.059 auf 3.761.006 Byte sowie 303.004 auf 9.226.243 Byte. Diese beiden Dateien sind kein Formatbeweis für 36731.

- In 10414 nennen 37 Abenteuer ein `RootFeatureName`. `ArtTest_Adventure` nennt `ArtTest_Terrain`.
- In 20015 unterscheiden 67 Abenteuer über `UseRootFeatureInsteadOfTerrainSettings` zwei Wege. 48 wählen direkt das Root-Feature, 19 benutzen die andere Einstellung. `Castle_Adventure` verweist über `AvailableTerrainSettings` auf `IslandTerrainSettings` und `SubterraneanTerrainSettings`. Beide nennen `Adventure_Terrain`. In der unterirdischen Variante ist `ValidDifficulties` auf Hard begrenzt.
- `MapGeneratorGlobalConstants[0].MapGeneration.TerrainStrataValues` enthält je Schwierigkeitsgrad unterschiedliche Anteile für drei Gesteinsschichten. Diese älteren Werte werden nicht in die Ausgabe des 36731-Lesers übertragen.

## Wie der C#-Server eine Karte erzeugt

**Nur Referenz.** Quellenstand `ref-projects/skysaga-csharp` bei `a2aa6657`. Die folgenden C#-Pfade sind relativ zu `Servers/Alpha10/SkySaga.Game/`. Der Server wurde weder gestartet noch in den Leser eingebunden.

1. **Karte wählen.** `AdventureRotation.Spec` nimmt die Kartenfelder, zieht einen Seed und ergänzt bei Bedarf die Größe. `Packets/MapSpec.cs` hält 14 Suchfelder, dazu unter anderem `Seed` und `FeatureName`. `Database/WorldStore.cs` und `Managers/World/MapSettings.AdventureTemplate` suchen für Abenteuer zuerst eine Vorlage nach dem Abenteuernamen und dann nach der Region.
2. **Laden oder generieren.** `Managers/World/WorldMapLoader.TryLoad` liest die Vorlage und verlangt selbst für den Generator eine nichtleere Voxelliste. `TerrainGenerator.Applies` prüft die Weltart Adventure, ein bekanntes Biom und die Wurzel `Adventure_Terrain` oder `FeatureGroup_Overground_Satsu_Village_Island`. Sonst platziert der normale Ladepfad die gespeicherten Voxel und Entitäten. Die vier Endgame-Karten `Data/Dungeon_*.json.gz` sind solche Rekonstruktionen.
3. **Grundform erzeugen.** `Managers/World/TerrainGenerator.cs` wählt den expliziten Generator aus Slot 12, ersatzweise für die fliegende Insel `Jungle_Island_NoSea`, sonst den ersten Generator des Bioms. `Map.Shape` formt die Küste aus einer abgerundeten Grundfläche und Rauschen. Zwei nach Gewicht gezogene Topografien werden über ein Auswahlrauschen gemischt. Höhe, Strand und Meer gehen in die Oberfläche ein. Die konkrete Küstenform, Glättung und Zufallsfolge stammen aus dem Emulator.
4. **Platz reservieren.** `TerrainGenerator.Build` ebnet die Ankunft, plant Landmarken, Questhändler, Feuerwerksfabrik, Höhlen, Riesenbäume und Wege. `TerrainLandmarks.cs` berücksichtigt Ausdehnung und Ausrichtung sowie Eltern von Räumen. `TerrainCaves.cs`, `TerrainGiants.cs` und `TerrainPaths.cs` enthalten eigene Regeln zu Abstand, Tunneln und Wegkosten.
5. **Blöcke und Objekte einsetzen.** `FillColumn` setzt Schichten, Deckmaterial, Küste, Wege und Grundgestein. Anschließend kommen Bauwerke und Riesenbäume. `Entities` ergänzt Meer, Luftschiff, Bäume, Kreaturen, Truhen, Erze, Landmarkenobjekte, Efeu, Höhlenobjekte und Pflanzen. Das ist eine eigene Logik neben den oben beschriebenen BPC-Regeln.
6. **Übertragen.** `WorldChunk.cs` speichert 32 mal 32 mal 32 Zellen. Der Index ist `x + 32*z + 1024*y`, Luft ist 255. `WorldManager.SendInitialChunks` sendet nach `BeginSync` die bereits belegten Chunks. `MapChunkManager.GetChunkSyncData` kopiert die Blockbytes ab Position 1 in `Data1`. `Data2` ist in diesem Pfad standardmäßig mit Nullen gefüllt. Die separate Methode zur Sechs-Bit-Packung in `WorldChunk` belegt für sich noch keine Verwendung beim Erstversand.

### Welche Informationen die Referenztabellen ergänzen

In `Bundled/36731/GeoData.json` verweist `MapSpecs[].Data.Adventure` auf `Adventures[].Name`. Dort liegen `RootFeature`, `RequiredFeatures` und `PrimaryAdventureQuest`. Weitere Anforderungen folgen aus `JobChallenges[].MapGenerationData.RequiredFeatures`. Für 38 der 40 Namen mit Präfix `AQ_` lautet die Wurzel `Adventure_Terrain`. Ausnahmen sind `AQ_Forest_Mastery_10` mit `Titan_Dungeon` und `AQ_Jungle_Mastery_10` mit der fliegenden Satsu-Insel. Endgame hat eigene Einträge. Beispielsweise führt `MapSpec_EndGame_ForestAdventure` über `EndGame_Adventure_Forest` zu `EndGameDungeonMapFill`.

- **Terrain.** `Biomes[].TerrainGenerators` führt zu zehn Generatoren. Für Forest sind `TerrainBase = StandardIsland`, `StrataGenerator = StandardStrata` und `TopLayerGenerator = ForestDefaultTopLayerGenerator` eingetragen. Weitere Parameter liefern `IslandGenerators`, `NoiseModules`, `Topographies` und `HeightMapGenerators`. Das Biom Mountain wählt zuerst Arctic. `Tools/maps/make_terrain.py` dient der Referenz zur Aufbereitung für `Data/Terrain.json`.
- **Dungeon-Baukasten.** 29 `DungeonSpecs` verweisen über 377 Rollen in `Pieces.*.Piece` auf 125 unterschiedliche der 132 `DungeonPieceSpecs`. Alle diese Verweise sind auflösbar. Die 132 Einträge beschreiben 121 Räume, sechs Treppen und fünf Korridore. Sie enthalten nur `Name`, `Index`, `Bounds`, `Category` und `Exits`. Ein Ausgang hat `Position` und `Direction`. Eine explizite Eintrittsrichtung und die Einheit der Grenzen sind nicht allgemein belegt. `DungeonSpec_AnimalPens` benennt zum Beispiel Eingangs- und Bossraum. Ein Voxelraster ist dort nicht enthalten.
- **Landmarken.** Die 269 `SharedLandmarkDatas` tragen Kennungen, Textschlüssel und Themenvarianten. Dagegen enthält `Data/AdventureBuildings.json` 40 tatsächlich platzierbare Vorlagen des Emulators. 39 Schlüssel stimmen mit Landmarkennamen überein. `Tools/maps/adventure_buildings.py` konstruiert sie. `AdventureBuildingTable.cs` lädt sie und `TerrainLandmarks.BuildLandmarks.Stamp` interpretiert `Blocks` je Material als Folgen aus X-Anfang, X-Ende, relativem Y und Z. `Props`, `Nested` und `Entrances` ergänzen Objekte und Anschlüsse. Namensgleichheit bestätigt keine historische Gebäudeform.

## Reichweite und nächster Nachweis

Zum Aufgabenbeginn wurden 78 Markdown-Dateien und 1.488 C#-Dateien im Projekt und den Referenzen thematisch durchsucht. Vertieft wurden die genannten Lade- und Generatorpfade für Alpha 10 sowie die dazugehörigen Stellen in `ref-projects/skysaga-csharp.wiki/` bei `9bae55dd`. Besonders relevant sind `Terrain-Generation.md`, `Worlds-and-Travel.md`, `Test-Maps.md`, `Home-Islands.md`, `Adventure-Quests.md`, `End-Game-Dungeons.md`, `Trees.md`, `Ore-Veins.md`, `Water.md` und `World-Edits.md`. `Blueprints.md` beschreibt einen eigenen Spielerbauplan-Pfad. Beta 1 ist kein Beleg für Alpha 10.

Für eine originalgetreue Kartenansicht fehlen vor allem zwei Verbindungen. Erstens braucht der Leser eine belegte Zuordnung von Blockbytes zu den Voxeldefinitionen. Zweitens braucht er ein zugängliches Originalraster oder einen belegten Generator mit Vergleichskarte, Seed und Kartenspezifikation. Mit den vorhandenen Daten lässt sich bereits die Darstellung einzelner Blöcke und die Auswahl ihrer Umgebung untersuchen. Eine im Emulator erzeugte Insel wäre eine getrennt zu kennzeichnende Rekonstruktion.
