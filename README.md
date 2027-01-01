# SkySaga Live-Inspektor

SkySaga: Infinite Isles als Andenken erhalten und seine Spielwelt wieder erkundbar machen. Das ist ein inoffizielles, nichtkommerzielles Spaßprojekt. Der erste Baustein ist eine eigenständige Rust-Anwendung, die lokal vorhandene Spieldaten durchsucht, ihre Zusammenhänge zeigt und lesbare Assets direkt aus den Quellen als Vorschau öffnet.

## Was wir bauen

- Einen durchsuchbaren Katalog für Texte, Quests, Items, Kleidung, Kreaturen, NPCs, Blöcke, Karten, Generatoren, Modelle, Animationen, Grafiken, UI und Audio.
- Eine Detailansicht mit Herkunft, Build, Rohdaten und Verweisen zwischen Assets. Ein Gegenstand kann zum Beispiel direkt auf ein Modell und ein Icon verweisen.
- Vorschauen für unterstützte Formate. Nicht auflösbare Referenzen und unbekannte Formate bleiben sichtbar statt aus dem Katalog zu verschwinden.
- Der Inspektor liest den Katalog beim Öffnen und bei jedem manuellen Neuladen aus den lokalen Dateien. Die Vorschau lädt die Daten des gewählten Modells bei der Auswahl. Dafür braucht es weder Client noch Server.

## Was unverändert bleibt

- Originalclient und Originaldaten bleiben unangetastet. Zuerst prüfen wir nur lesend; spätere Bearbeitung wäre separat, mit eigenen Projektdateien und ohne Änderungen am Original.
- Die lokale Simulation eines Servers ist eine getrennte, spätere Projektspur. Ziel ist Kompatibilität mit einem unveränderten Client. Ob die vorhandene Referenz diesen Anspruch erfüllt, ist nicht verifiziert.
- Keine Weitergabe von Client, Assets, extrahierten Inhalten oder geschützten Vorschauen ohne geklärte Rechte. Nichtkommerziell bedeutet nicht automatisch erlaubt.

## Erste Version

Der Inspektor zeigt Spielinhalte, keine allgemeine Dateiliste. Die CLI kann den technischen Dateibestand weiterhin ausgeben. Quellen lassen sich manuell neu laden.

- **Questtexte** zeigt zusammengehörige Titel und Beschreibungen. Die Zuordnung ist aus benachbarten Text-IDs abgeleitet. Unbekannte Mengen, Gegenstände und Ziele bleiben als Platzhalter sichtbar. Unter **Texte** kannst du die Sprachfassungen vergleichen.
- **Items** liest die Felder für Namen, Beschreibungen, Modelle und Icons aus den Sektoren der Archive. **Entitäten** zeigt die benannten Knoten mit ihren Modellverweisen.
- **Bilder** öffnet Originaltexturen, Himmelsbilder und die sechs Seiten einer Würfeltextur im Raster. Dazu kommen lose PNG-, JPEG- und WebP-Dateien.
- **Modelle** bündelt die darstellbaren Modelle und zeigt zugeordnete Anbauteile beim jeweiligen Hauptmodell. Der 3D-Viewer zeigt die Originalgeometrie mit den zugeordneten Farbtexturen. Suche nach Spielname, technischem Schlüssel oder Ressourcen-ID. Die Sprachwahl aktualisiert eindeutige Titel aus den Sprachtabellen. Bei Mehrdeutigkeit bleibt der technische Name sichtbar.
- **Bewegung** steht direkt über dem Modell, wenn es passende Animationen oder Posen gibt. Eine Animation läuft in einer Schleife. Eine Pose zeigt eine einzelne feste Haltung. Beides lässt sich im selben Menü auswählen.
- **UI** verknüpft Layoutdaten über die Ressourcen-IDs mit Bildern.
- **Sounds** zeigt eine Wellenform und spielt unterstützte lokale WAV-Dateien ab.

### Modelle ansehen

Unter **Modelle** kannst du über **Alle Kategorien** einen Bereich auswählen. **Baum** gruppiert Modelle nach ihren technischen Namen. Ein Klick auf eine Gruppe öffnet oder schließt sie. Die Zahl rechts gibt die Trefferzahl an. Die Suche öffnet passende Zweige automatisch. **Liste** sortiert die Treffer alphabetisch.

Zu den Modellen erscheinen die zugeordneten Originalbilder. Mehrere Modelle können sich ein Symbol teilen.

Die Liste verwendet die Spieltexte der gewählten Sprache. Bei mehreren belegten Namen öffnet **Spielnamen** die Liste der Bezeichnungen. Alle sind durchsuchbar. Fehlt ein eigener Sprachtext, bleibt der technische Name sichtbar.

Bei zusammengesetzten Modellen gibt es rechts eine Checkliste. Einteilige Modelle behalten den ganzen Platz für die Vorschau.

- **Bauteile** zeigt die getrennten Netze eines Modells und direkt angebaute Objekte. Suche zum Beispiel nach `Clamp` und wähle einen Baldachin. Ein Häkchen schaltet alle vier Klemmen. **Einzeln** öffnet den eigenständigen Anbau mit seinen Texturen und Bewegungen. **Zurück** führt zum Hauptmodell.
- **Features** zeigt die zugeordneten Körperteile. Teile am selben Platz ersetzen einander. **Alle aus** zeigt die Basis. **Zurücksetzen** stellt die Vorauswahl wieder her.

Ein Häkchen ändert nur die aktuelle Vorschau. Die Körperbewegung läuft weiter. Bei Gesichtern trennt der Viewer Haut, Augen und Mund. Er zeigt jeweils den im Material voreingestellten Ausdruck.

Körperteile und Anbauten werden über die Verweise in den Originalsektoren zugeordnet. Die Auswahl im Inspektor sagt nichts darüber aus, welche Kombinationen im Spiel freigeschaltet sind.

Im 3D-Viewer mit der linken Maustaste drehen, mit dem Mausrad zoomen und mit der rechten Maustaste verschieben. Doppelklick oder **Einpassen** setzt die Kamera zurück. **Texturen** und **Licht** lassen sich einzeln umschalten. **Quelle & JSON** zeigt die beteiligten BPC-Einträge unter `actor` und `parts`.

Bei Modellen mit abspielbaren Animationen startet die erste passende Bewegung automatisch. Mit **Pause** anhalten, den Zeitregler auf die gewünschte Stelle ziehen und mit **Start** fortsetzen. Das Tempo lässt sich zwischen 0,25× und 2× umstellen. Die geöffnete Bewegungsliste nutzt den verfügbaren Platz im Fenster. Bei langen Listen bleibt die Suche beim Scrollen sichtbar. Bei der Truhe `o_devi_Chest_Generic_Major` kann man zum Beispiel das Öffnen abspielen oder die offene und geschlossene Haltung einzeln auswählen.

Zum Ausprobieren in Build 36731 nach `o_devi_Camp_Fire` suchen und zwischen Deutsch und Englisch wechseln. Nach Änderungen an den Archiven unter **Quellen verwalten** den **Katalog laden**.

Der Rust-Leser öffnet BPC v6. Große Geometriepuffer und Bildpixel werden bei Bedarf gelesen. Der Viewer prüft die Bewegungen am geladenen Modell. Additive Clips ohne zugeordnete Grundpose bleiben ausgeblendet. Shader-Effekte und der Decoder für Originalsound bleiben offen. Die [Formatdokumentation](docs/BPC-36731.md) enthält Messwerte für Build 36731 und beschreibt die Grenzen der Zuordnung.

### Level Explorer

Im Reiter **Level Explorer** kannst du durch den Wald aus dem Burgpanorama gehen oder über die Zinnen fliegen. **Gehe zu** führt zum Tor, in den Wald, ins Lager und zu den animierten Figuren und Flaggen. **Pause** hält die Bewegungen an. Die Kamera lässt sich weiter bedienen.

| Eingabe | Wirkung |
| --- | --- |
| Linke oder rechte Maustaste in der Welt halten | Zeiger ausblenden, in der Mitte halten und umsehen. Loslassen oder **Esc** gibt ihn frei. |
| **W A S D** | Vorwärts, links, rückwärts, rechts |
| **F** | Zwischen Gehen und Fliegen wechseln |
| **Q / E** | Absteigen oder aufsteigen und dabei in den Flug wechseln |
| **Umschalt** | Schneller bewegen |
| Pfeiltasten und Mausrad | Blick drehen und zoomen |
| **Pos1** oder **Startblick** | Zurück zur Lichtung |

Die Markierung **Rekonstruktion** erklärt beim Darüberfahren die Herkunft der Szene. Der Inspektor lädt die Modelle, Texturen, Materialtabellen und Bewegungen aus den lokalen Originalarchiven. Der Bauplan ist dem Panorama nachempfunden. Die [Levelanalyse](docs/LEVELS-36731.md) trennt die belegten Daten von den Annahmen für Gelände, Blockform und Baumteile. Der Explorer braucht keinen Referenzordner und keinen laufenden Spielserver. Beim Verlassen des Reiters bricht ein laufender Ladevorgang ab. Eine bereits geladene Szene gibt ihre Geometrie, Texturen und Animationen frei.

### Bauen und starten

Voraussetzung: aktuelles Rust stable mit Cargo. Auf Windows wird die MSVC-Toolchain mit den Visual Studio Build Tools (Desktopentwicklung mit C++) empfohlen. Auf Linux benötigt die Desktop-Version die üblichen X11-/Wayland- und OpenGL-Bibliotheken; für Ubuntu stehen die Pakete im [CI-Workflow](.github/workflows/ci.yml). Die CLI benötigt keine Desktop-Bibliotheken.

```sh
cargo build --locked
cargo build --locked --features desktop --bin skysaga-desktop
cargo run --locked --features desktop --bin skysaga-desktop
```

Im Fenster den Spielordner oder direkt seinen Unterordner `Client` angeben. Katalog, Suche und Vorschau verwenden die Originalinstallation. `ref-projects/` dient ausschließlich zum Nachschlagen.

Unter **Quellen verwalten** kannst du einen zusätzlichen flachen Medienordner mit Bildern und WAVs auswählen. Nach Änderungen den Katalog neu laden. Eigene Übersetzungen lassen sich über eine flache JSON-Datei einblenden. Die Schlüssel für Items sind `item:<Ressourcen-ID>` und `item-description:<Ressourcen-ID>`. Für Questtexte gelten `quest:<Titel-ID>` und `quest-description:<Titel-ID>` mit der angezeigten hexadezimalen ID.

Die CLI liest denselben Katalog. Passe den lokalen Spielpfad an deine Installation an.

```sh
cargo run --locked -- --original "game-data/SkySaga Alpha V10 b36731"
cargo run --locked -- --original "game-data/SkySaga Alpha V10 b36731" --json
```

Mit `cargo run --locked -- bpc-levels "game-data/SkySaga Alpha V10 b36731"` liest die CLI Voxeloberflächen, Umgebungen, Objektvorlagen und Platzierungsregeln direkt aus den Originalarchiven. Die [Levelanalyse](docs/LEVELS-36731.md) erklärt die JSON-Ausgabe und welche Teile einer Insel noch fehlen.

Die Installation und die Referenzprojekte liegen außerhalb der Versionsverwaltung. JSON-Ausgaben mit Spieldaten lokal behalten.

Die [Bestandsanalyse](docs/ANALYSE.md) dokumentiert Quellen und Formatgrenzen. Die [Arbeitsregeln](AGENTS.md) halten Umfang und Leitplanken fest.
