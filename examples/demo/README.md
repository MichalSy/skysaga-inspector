# Synthetische Demo

Alle Daten in diesem Ordner sind frei erfunden und dienen nur dazu, den Inspektor ohne SkySaga-Installation auszuprobieren. Die Versionsnummer wählt den vom Inspektor unterstützten Adapter. Die Datei mit der Endung `.bpc` ist ein Textplatzhalter, kein Spielarchiv.

```sh
cargo run --locked -- --original examples/demo/original --reference examples/demo/reference
cargo run --locked --features desktop --bin skysaga-desktop -- examples/demo/original examples/demo/reference
```

In der Desktop-Ansicht nach `DemoQuest` suchen und die Verweise zu `DemoReward`, `DemoList`, `DemoItem` und `DemoEntity` öffnen.

In der Kategorie **Bilder** steht `DemoImage.png`. Die Vorschau zeigt die Pixel der mitgelieferten, selbst erstellten Testgrafik. Wenn du den Desktop nur mit `examples/demo/original` startest, öffnet er direkt diese Bildansicht.

Unter **Sounds** kannst du `DemoSound.wav` abspielen und das synthetische Ereignis `DemoEvent` in seiner Bankzuordnung betrachten. `DemoModel` enthält nur drei Voxelfelder und ist im CLI-Katalog enthalten. Im 3D-Viewer erscheinen nur Modelle mit darstellbarer Oberfläche. Unter **UI** zeigt `DemoPanel` Farben aus einer einfachen Stildefinition. Unter **Quellen verwalten** kannst du die eigene [Beispielübersetzung](translation-de.json) hinzufügen und `DemoQuest` und `DemoItem` mit lesbaren Texten öffnen.
