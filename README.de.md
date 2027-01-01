[English](README.md) · **Deutsch**

<img src="desktop/assets/icon.svg" width="96" alt="OpenReleasePilot-Icon">

# OpenReleasePilot

Zwei Desktop-Apps in einem Repository, die sich die Rust-Bibliothek `desktop/core` teilen:

- **OpenReleasePilot** kümmert sich um die Repositories auf GitHub und GitLab, die du auswählst. Claude Code
  erledigt die Arbeit, du triffst die Entscheidungen: Die App liest den Zustand, prüft und mergt Pull bzw.
  Merge Requests, räumt gemergte Branches auf, taggt Releases (Patch, Minor oder Major), wartet auf das
  veröffentlichte Release und hält eine README, weitere Dokumentation oder ein Wiki aktuell. Alles, was auf
  GitHub, GitLab oder in einem Wiki etwas ändert, zeigt sie vorher als konkreten Vorschlag und führt es erst
  nach deiner Freigabe aus.
- **OpenFTPUpload** lädt fertige lokale Ordner per SFTP auf Webserver (siehe
  [OpenFTPUpload](#openftpupload)). Sie nutzt kein Claude, baut nichts und führt kein Git aus. Trotz des
  Namens spricht sie weder FTP noch FTPS.

Die beiden Apps sind unabhängig voneinander; installiere die, die du brauchst.

## OpenReleasePilot

OpenReleasePilot hat zwei Bereiche, umschaltbar in der Seitenleiste, und ihre Einstellungen unter
**Einstellungen** unten darin:

| Bereich | Wofür |
|---|---|
| **Repositories** (Startansicht) | die verwalteten Repositories mit ihrem Zustand, offene Aufträge und die Entscheidungen, auf die sie warten; Repositories auswählen und einen Pflegeauftrag starten |
| **Aufträge** | jeder Pflegeauftrag: Schritte, Pläne, Vorschläge mit Diff, Ergebnisse und Log; laufende, wartende und bisherige |

Jede Ansicht hat oben rechts höchstens eine Hauptaktion; Aktualisieren (↻) und Öffnen einer Seite (↗)
stehen als Symbole daneben, seltene und nicht umkehrbare Aktionen im ⋯-Menü. Karten öffnen per Klick.

Solange die App läuft, zeigt ein Symbol in der Menüleiste, wie es steht: wie viele Repositories blockiert
sind, Aufmerksamkeit brauchen oder in Ordnung sind, die betroffenen Repositories mit ihrem Hauptgrund, die
offenen Aufträge und ob eine neue Version da ist. Die Zahl neben dem Symbol sind die Entscheidungen, die auf
dich warten. Ein Klick auf ein Repository oder einen Auftrag öffnet ihn im Fenster; **Status aktualisieren**
liest alle Repositories neu. Das Symbol zeigt nur, was die App schon weiß, und liest selbst nichts nach.
Das Fenster zu schließen beendet die App nicht: Sie bleibt in der Menüleiste (ohne Dock-Symbol), laufende
Aufträge gehen weiter. Beendet wird sie über **OpenReleasePilot beenden** im Menü oder ⌘Q.

## Erste Schritte

Die App beginnt mit **Repositories auswählen**: Sie listet die lokalen Git-Klone in deinem Repo-Ordner,
deren Origin auf GitHub liegt, und du hakst an, um welche sie sich kümmern soll; die lokale Kopie trägt
sie gleich mit ein. Mehr ist nicht nötig: keine Website, kein SFTP-Zugang, kein Release. Ein lesender
Statuscheck geht ohne Claude; ein Pflegeauftrag braucht Claude Code und die angemeldete GitHub-CLI, ein
README-Auftrag darüber hinaus nur Git-Zugriff auf das Repository.

## Verwaltete Repositories

Die App führt eine eigene Liste von Repositories (Identität: `owner/name` ohne Rücksicht auf Groß- und
Kleinschreibung, dazu die GitHub-ID). Jedes lässt sich deaktivieren (bleibt lesbar, kein Auftrag nimmt
es) oder aus der Liste nehmen; dabei wird nichts gelöscht, weder auf GitHub noch die lokale Kopie noch
eine Website-Konfiguration. Im Abschnitt **Verwaltung** des Repositorys:

- **Lokale Kopie** (optional): nur fürs Aufräumen lokaler Branches und für Claudes Blick in den Code bei
  der PR-Prüfung. Status und PR-Pflege gehen auch ohne.
- **Release-Regel**: ob die App die nächste Version taggen darf, mit welchem Tag-Präfix (`v` für
  `v1.2.3`, leer für `1.2.3`), und ob ein Workflow des Repositorys zu jedem Tag ein GitHub-Release
  veröffentlicht. Ohne Regel taggt die App nie; sie errät keine Versionierung.
- **Veröffentlicht durch** (nur GitHub): für ein Repository, dessen Release der Tag eines anderen
  verwalteten Repositorys erzeugt, mit demselben Tag, etwa ein öffentliches Repository, in das ein
  privates exportiert. Ein solches Repository hat keine eigene Release-Regel: die App taggt es nie. Ein
  Auftrag, der das Quell-Repository taggt, nimmt es mit (siehe [Release-Ketten](#release-ketten)). Nur
  eine Stufe: die Quelle hat eine Release-Regel und wird nicht selbst durch ein anderes veröffentlicht.

Enthält die lokale Kopie `.openreleasepilot/site.json` (oder das ältere `.openftpupdater/site.json`),
steht das Repository als **Website-Projekt** da. Gepflegt wird es wie jedes andere; die Website selbst
aktualisiert und veröffentlicht die App nicht.

## Zustand der Repositories

**Status aktualisieren** (↻ oben rechts) liest nur bei GitHub: kein Claude, keine Kosten, kein Schreiben, kein
`git fetch`. Gelesen wird beim ersten Öffnen des Bereichs und auf Anforderung, nie im Hintergrund; schlägt
das Lesen fehl, bleibt der ältere Stand sichtbar, aber als alt markiert, und Daten älter als fünf Minuten
gelten als veraltet. Ohne `gh`-Anmeldung lassen sich öffentliche Repositories trotzdem lesen (GitHub
erlaubt dann 60 Anfragen pro Stunde; ein Repository braucht etwa acht).

| Zustand | Wann |
|---|---|
| **Blockiert** | die CI des Default-Branches ist fehlgeschlagen, oder das Repository ist nicht lesbar (GitHub antwortet mit 404 oder verweigert den Zugriff; 404 kann auch „privat ohne Zugriff“ heißen) |
| **Aufmerksamkeit nötig** | offene Dependabot-Pull-Requests, Commits seit dem letzten Release oder Tag, das Repository, durch das es veröffentlicht wird, hat eine neuere Version als sein eigenes neuestes Release (ein fehlgeschlagener oder laufender Export), oder (sobald die Detailansicht sie gelesen hat) Pull Requests mit Konflikt oder roter CI |
| **Unbekannt** | nichts davon, aber nötige Angaben fehlen, sind unvollständig oder alt: CI läuft noch, keine Checks gefunden, unklares Ergebnis, Abfrage fehlgeschlagen |
| **In Ordnung** | alles Nötige wurde erfolgreich und vor Kurzem gelesen, und es gibt nichts zu tun |

Fehlende Release-Angaben allein verhindern „In Ordnung“ nicht; fehlende oder unvollständige Angaben
ergeben es nie. Ein offener Pull Request von einem Menschen ist für sich kein Befund, und ein roter Pull
Request blockiert das Repository nicht. Archivierte Repositories und solche ohne Schreibzugriff bleiben
lesbar, aber die Pflege ist gesperrt. Zustand eines Repositorys und Fortschritt eines Auftrags stehen
getrennt: Ein Repository kann Aufmerksamkeit brauchen, während ein Auftrag schon daran arbeitet.

Über den Karten filtern eine Namenssuche und die Zustände „Aufmerksamkeit“, „Blockiert“ und
„Unbekannt“ die Übersicht; „Alle Treffer“ wählt nur sichtbare Repositories aus, und eine Auswahl
außerhalb des Filters bleibt erhalten und wird als ausgeblendet gezählt.

Die Detailansicht betrifft nur dieses Repository: oben CI, Release und Datenstand in einer Zeile und ein
offener Auftrag als Hinweis mit Link, danach Befunde, die Pull Requests mit Zielbranch, Autor, CI und
Mergebarkeit, die zugeordneten Inhaltsziele mit ihrem zuletzt erreichten Stand und die
Sicherheitsprüfung (mit kritischen oder wichtigen Befunden vor den Pull Requests). Aufklappbar folgen
**Technische Details** (Default-Branch und HEAD-Commit, CI mit ihrem Commit, Release und Tag, Commits seit
dieser Basis, nur wenn sie ein Vorfahr von HEAD ist, sonst „nicht bestimmbar“, Release-Regel, lokale
Kopie) und die **Verwaltung**.

## Sicherheitsprüfung

**Sicherheit prüfen** (in der Übersicht im ⋯-Menü für alle oder die ausgewählten Repositories, oder im Abschnitt
**Sicherheit** eines Repositorys) liest nur GitHub: kein Claude, keine Kosten, kein Schreiben, etwa 10
bis 20 Anfragen je Repository. Sie ist vom Zustand oben getrennt und läuft nur auf Wunsch. Das Ergebnis
steht mit dem Schlimmsten zuerst; was in Ordnung oder nicht lesbar ist, ist eingeklappt.

| Prüfung | Befund, wenn |
|---|---|
| **Direkte Pushes auf den Default-Branch** | weder ein Ruleset noch der klassische Branch-Schutz Pull Requests verlangt (kritisch); der klassische Schutz Admins ausnimmt (Hinweis) |
| **Force-Push und Löschen** | Force-Pushes erlaubt sind (kritisch) oder der Branch gelöscht werden kann (wichtig) |
| **Pflicht-Checks vor dem Merge** | keine Status-Checks verlangt werden (Hinweis) |
| **Secret Scanning**, **Push Protection** | aus (wichtig); offene Secret-Alerts (kritisch) |
| **Dependabot-Alerts**, **Sicherheitsupdates** | Alerts aus (wichtig), offene Alerts (kritisch bei hoch/kritisch, sonst wichtig), Sicherheitsupdates aus (Hinweis) |
| **Code Scanning (CodeQL)** | nicht eingerichtet (Hinweis), offene Alerts nach Schwere |
| **Rechte des Workflow-Tokens** | der `GITHUB_TOKEN` standardmäßig schreiben darf oder Workflows PRs freigeben dürfen (wichtig) |
| **Private Meldung von Sicherheitslücken**, **SECURITY.md** | nur öffentliche Repositories: aus oder fehlt (Hinweis) |
| **Deploy-Keys mit Schreibrecht** | es welche gibt (Hinweis) |

Viele Einstellungen sieht nur ein Admin mit angemeldetem `gh`; was nicht lesbar ist, heißt
**Nicht prüfbar**, nie „in Ordnung“. Wo möglich bietet ein Befund eine Behebung an, für Admins eines
nicht archivierten Repositorys: **Beheben …** zeigt sie mit genau dem, was sich auf GitHub ändert und was
es brechen kann; du wählst, was ausgeführt wird (Behebungen mit Warnung sind zunächst abgewählt). Jede
fügt nur Schutz hinzu, nichts wird gelockert oder entfernt:

- **Nur noch über Pull Requests** / **Force-Push und Löschen verbieten**: legt das Repository-Ruleset
  `OpenReleasePilot: Default-Branch` für den Default-Branch an oder ergänzt es (Pull Requests ohne
  Pflicht-Review, damit du eigene weiter mergen kannst; kein Force-Push, kein Löschen; auch für Admins).
  Eine Regel desselben Typs, die schon da ist, bleibt wie sie ist.
  Private Repositories brauchen für Rulesets GitHub Pro, Team oder Enterprise.
- **Secret Scanning**, **Push Protection**, **Dependabot-Alerts** und **-Sicherheitsupdates**,
  **CodeQL-Default-Setup**, **private Meldung von Sicherheitslücken**: eingeschaltet.
- **Workflow-Token nur lesend**: Standardrechte des `GITHUB_TOKEN` auf Lesen, Workflows dürfen keine PRs
  freigeben; die App nennt die Workflows ohne eigene `permissions:`, die dadurch Schreibrechte verlieren.

Nicht, solange ein offener Auftrag das Repository hält. Was GitHub ablehnt (fehlende Lizenz, fehlender
`gh`-Scope wie `admin:repo_hook` für Dependabot), steht je Behebung im Ergebnis; danach wird das
Repository neu geprüft. Geleakte Secrets, offene Alerts, Pflicht-Checks und Deploy-Keys bleiben bei dir,
mit Link auf die passende GitHub-Seite.

## Pflegeaufträge

Repositories auf ihren Karten auswählen (oder eines öffnen) und **Pflegen …** wählen. Ein Auftrag
besteht aus den Tätigkeiten, die du wählst, jede optional:

- **Pull Requests**: Claude bewertet jeden offenen PR auf den Default-Branch, die App mergt, schließt
  oder bittet Dependabot um einen Rebase (Regeln unten).
- **Aufräumen**: gemergte Branches auf GitHub und in der lokalen Kopie löschen.
- **Release**: die nächste Version taggen, wo eine Release-Regel besteht, sobald die CI genau dieses
  Commits grün ist, und, wenn die Regel es sagt, auf das veröffentlichte GitHub-Release warten. Je
  Auftrag wählst du **Patch**, **Minor** oder **Major** (`1.2.3` → `1.2.4`, `1.3.0`, `2.0.0`), bei
  mehreren Repositories auch je Repository abweichend, und ob
  vorher die Versionsdateien und das CHANGELOG auf die neue Version gebracht werden (Release-Vorbereitung,
  unten). PR-Pflege bedeutet nicht mehr automatisch einen Tag.
- **Inhaltsziele**, die die gewählten Repositories speisen: README/Dokumentation oder Wiki, jeweils mit
  der für diesen Auftrag gewählten Basis (neuestes Release oder aktueller Stand des Default-Branches).
- **Aufgaben aus der Analyse**, z. B. eine Dependabot-Konfiguration als Vorschlags-PR (siehe
  [Analyse, Gedächtnis und Aufgaben](#analyse-gedächtnis-und-aufgaben)).

Die App macht daraus Schritte und führt sie so weit aus, wie es ohne dich geht: lesen, Claudes
Bewertung, Inhalte in ihrem eigenen Arbeitsordner vorbereiten. Bevor sich außerhalb etwas ändert, hält
sie mit einem konkreten Vorschlag an: dem Pflegeplan (jede Aktion lässt sich ausnehmen; Merges, von denen
Claude abrät, die nach den Regeln der App aber zulässig sind, stehen zum Anhaken bereit; sonst lässt sich
nichts hinzufügen) oder einer Inhaltsänderung mit Diff und den Prüfungen der App. Die
Freigabe setzt den Auftrag fort; einzeln starten musst du nichts. Ein Tag ist kein Release: Ein Schritt,
der das Release braucht, wartet darauf (bis zu 30 Minuten je Blick, danach wartet der Auftrag sichtbar,
und **Erneut prüfen** schaut wieder nach). Ein fehlgeschlagener Schritt stoppt die Schritte, die von ihm
abhängen; unabhängige laufen weiter, und ein Teilerfolg wird als solcher angezeigt.

| Zustand des Auftrags | Bedeutung |
|---|---|
| **Geplant** | bereit zum Fortsetzen |
| **In Vorbereitung** / **Läuft** | die App liest, bereitet vor oder führt einen freigegebenen Schritt aus |
| **Freigabe nötig** | ein Plan oder Vorschlag wartet auf deine Entscheidung |
| **Wartet** | wartet auf etwas außerhalb der App: CI, einen Release-Workflow |
| **Blockiert** | geht ohne dich nicht weiter: ein Konflikt, eine geänderte Voraussetzung, ein unterbrochener Lauf |
| **Erfolgreich**, **Teilweise erfolgreich**, **Fehlgeschlagen**, **Abgebrochen** | beendet, mit Grund |

Aufträge liegen im Datenordner der App (eine Datei je Auftrag, nach jeder Änderung atomar geschrieben),
mit Plan, Freigaben, festgehaltenen Quellständen, jedem Ergebnis und dem Log. Ein Neustart vergisst
nichts und startet nichts von selbst: Ein laufender Auftrag gilt danach als unterbrochen, und
**Fortsetzen** prüft zuerst bei GitHub (oder im Wiki, oder im Klon), ob ein begonnener Schreibschritt
stattgefunden hat, bevor irgendetwas anderes läuft; so wird nichts doppelt gemergt, kommentiert,
getaggt, eröffnet oder veröffentlicht. Eine Freigabe gilt nur für den unveränderten Vorschlag: Ein
geändertes Ziel, eine geänderte Repository-Konfiguration, ein neueres Release einer Release-basierten
Quelle oder eine veränderte Datei lässt den Schritt erneut fragen. **Abbrechen** hält nach dem laufenden
Teilschritt an; nichts Erledigtes wird zurückgenommen. Ein Repository oder ein Inhaltsziel gehört
höchstens zu einem offenen Auftrag, und es läuft immer nur ein Auftrag.

Neue Aufträge können keine Website enthalten. Ältere offene Aufträge mit einem Website-Schritt bleiben
lesbar; der Schritt wird übersprungen, mit dem Hinweis, dass Websites nicht mehr automatisch aktualisiert
werden. Ein dafür schon vorbereiteter lokaler Commit bleibt unveröffentlicht im Website-Projekt.

## Analyse, Gedächtnis und Aufgaben

Was die App über ein Repository weiß, liegt nur in ihrem Datenordner
(`~/Library/Application Support/OpenReleasePilot/repos/`), nie im Repository. Zu sehen und zu löschen
unter Repository → **Analyse und Gedächtnis**.

- **Analyse**: Bei **Status aktualisieren** liest die App die lokale Kopie, ohne Claude und ohne Netz:
  den zuletzt geholten Default-Branch (`origin/HEAD`, sonst `HEAD`), nur Committetes. Erkannt werden
  Stack (Cargo, npm, Python, Go, Docker), CI-Konfiguration, Dependabot oder Renovate, Tests, CHANGELOG,
  Versionsdateien (dieselben wie bei der Release-Vorbereitung), `CLAUDE.md`/`AGENTS.md`, eigene Skills
  unter `.claude/skills` und `site.json`. Gespeichert mit dem Commit, den sie beschreibt; neu gelesen
  nur, wenn sich der Commit ändert. Ohne lokale Kopie gibt es keine Analyse, und die Aufträge behalten
  ihre bisherigen Standardwerte.
- **Gedächtnis**: Aufträge merken sich je Repository Claudes Bewertungen der PRs, Fehlschläge (mit
  Zähler, wenn sie in mehreren Aufträgen wiederkehren) und was du ausgelassen oder verworfen hast;
  höchstens 60 Notizen, die ältesten fallen weg. Claude bekommt sie bei der PR-Bewertung und bei
  Reparaturen als Material mit, ausdrücklich nicht als Anweisung, ebenso den Hinweis auf
  `CLAUDE.md` und Skills des Repositorys.
- **Aufgaben**: Aus der Analyse bietet der Pflegedialog Aufgaben an, jede mit ihrer Stufe:
  **nur vorschlagen** (ein Hinweis, die App tut nichts), **mit Freigabe** (Vorschlag, dann deine
  Freigabe) oder **automatisch** (nur Lesendes oder Umkehrbares, z. B. Nachweise in der Wegwerf-Kopie).

| Aufgabe | Stufe | Wann |
|---|---|---|
| PRs prüfen und übernehmen | mit Freigabe | vorausgewählt, wenn PRs offen sind |
| Mit Nachweisen prüfen | automatisch | vorausgewählt mit lokaler Kopie und erkannten Tests |
| Release taggen | mit Freigabe | gesperrt mit Begründung, wenn weder CI-Konfiguration noch Checks erkannt sind |
| Versionsdateien und CHANGELOG anpassen | mit Freigabe | vorausgewählt, wenn CHANGELOG.md oder Versionsdateien da sind |
| Dependabot-Konfiguration vorschlagen | mit Freigabe | GitHub, Abhängigkeiten erkannt, weder Dependabot noch Renovate: die App schreibt `.github/dependabot.yml` (wöchentlich, je Manifest-Ordner) im Arbeitsordner, zeigt den Diff und eröffnet nach Freigabe einen PR; mergen tust du |
| CI einrichten | nur vorschlagen | keine CI erkannt |

## Regeln der Repository-Pflege

Die App entscheidet, nicht Claude: Ein Pull Request braucht genau eine gültige Bewertung (grün oder gelb
für einen Merge, eine Begründung fürs Schließen); rote, fehlende, doppelte oder ungültige Bewertungen
lassen ihn offen. Claudes „offen lassen“ ist ein Rat, kein Veto: Einen Pull Request, den Claude grün oder
gelb bewertet und den GitHub als mergebar mit grüner CI meldet, bietet der Plan unter **Zur Wahl** an,
nicht angehakt und mit Claudes Begründung; angehakt wird er nach deiner Freigabe gemergt, mit denselben
Prüfungen wie jeder andere Merge. Der Plan wartet dann auf deine Entscheidung, statt mit „nichts zu tun“
zu enden. Ein Tag, der nur auf einen solchen Merge folgen würde, wird mitgeplant und entfällt wieder,
wenn nichts gemergt wird. Die Bewertung folgt den Regeln des Skills `dependabot-pr`: Risikoklasse (grün, gelb,
rot; unter 1.0 zählt die erste Stelle ungleich null als Major), Release-Notes aus dem offiziellen
Repository, in Dependabot-PRs nur Manifest-, Lock-, Workflow- und Dockerfiles, SHA-Pins von Actions,
zusammengehörige Abhängigkeiten nur gemeinsam, Majors gegen die tatsächliche Nutzung im Code. Das kostet
Claude-Nutzung, je nach Modell und Zahl der PRs etwa ein paar Cent bis rund einen Dollar pro Repository.

**Mit Nachweisen** (standardmäßig an, braucht die lokale Kopie): Statt zu vermuten, baut und testet
Claude jeden PR in einer Wegwerf-Kopie (Worktree der lokalen Kopie, auf dem Commit der Vorschau) und
schreibt bei Bedarf einen kurzen Test (gleiche Hashes für bekannte Eingaben, gleiche Pfade). Die Shell
läuft in der Sandbox von Claude Code: schreiben nur in den Wegwerf-Ordnern und einem Nachweis-Cache im
Temp-Ordner (eigene Paket-Caches, nie die deinen), Netz nur zu Paket-Registries, Zugangsdaten wie
`~/.ssh` und `~/.config/gh` nicht lesbar; `gh`/`glab` laufen nur so weit außerhalb der Sandbox, wie die
Leseregeln es erlauben. Build-Skripte der Abhängigkeiten laufen dabei auf diesem Mac, in dieser Sandbox.
Gepusht wird nichts, die Kopien werden nach der Bewertung gelöscht. Was Claude ausgeführt hat, steht im
Plan als **Nachweis**; ein Major mit grüner CI, dessen Breaking Changes den genutzten Code nachweislich
nicht treffen, ist gelb statt rot. PRs, die Claude offen lässt, stehen als „N brauchen dich“ da, nicht
als „Nichts zu tun“.

**Reparieren lassen:** Lässt Claude ein Update offen, weil der Code angepasst werden muss (eine entfernte
API, der Build bricht), und ist die Anpassung überschaubar, beschreibt Claude sie, und der Plan bietet sie
unter **Reparieren lassen** an, nicht angehakt. Angehakt passt Claude nach der Freigabe den Code in einer
Wegwerf-Kopie auf dem Commit des Updates an, in derselben Sandbox; fertig ist es erst mit grünem Build und
grünen Tests. Die App prüft die geänderten Dateien (keine Pipeline-Dateien, nichts unter `.git`, nichts
gelöscht, Größengrenzen), legt über die API einen Commit auf den Commit des Updates und öffnet daraus einen
neuen PR vom Branch `openreleasepilot/fix-<n>`. Der Branch des Updates bleibt unberührt (Dependabot würde
einen Branch mit fremden Commits nicht mehr neu aufbauen); nach dem Merge der Reparatur schließt der Bot
seinen PR selbst. Gemergt wird beim Reparieren nichts: Den neuen PR bewertet der nächste Pflegeplan wie den
eines Menschen (Diff vollständig, höchstens gelb), mit einem eigenen Claude-Lauf, und gemergt wird nur
nach deiner Freigabe. Eine Reparatur, die Update-, Signatur- oder Zugangsdaten-Code berührt (z. B.
`update.rs`, `verify.rs`), steht nur zur Wahl und wird nie von selbst eingeplant. Ein Abbruch mitten in der
Reparatur wird beim Fortsetzen erkannt: Ist der PR schon offen, gilt sie als erledigt.

**Release-Vorbereitung (Versionsdateien und CHANGELOG):** Mit dieser Option klont der Release-Schritt
zuerst den Default-Branch in den Arbeitsordner der App, genau auf dem Commit, den die Merges dieses
Auftrags hinterlassen haben, und bringt das Repository auf die neue Version, ohne Claude und ohne zu raten:

- `Cargo.toml` (`[package]`, `[workspace.package]`), die eigenen Pakete in `Cargo.lock`, `package.json`,
  `package-lock.json` (oberste Ebene und Wurzelpaket), `tauri.conf.json`, `pyproject.toml` (`[project]`,
  `[tool.poetry]`), `Chart.yaml` (`version`, `appVersion`) und `VERSION`/`version.txt`, wo immer sie
  liegen (nicht in `node_modules`, `vendor`, `target`, `dist`, `build`, `.venv`), aber nur dort, wo genau
  die Version des letzten Tags steht;
- eine README im Wurzelordner nur in Zeilen, die das Repository nennen (etwa `MyApp-1.2.3.pkg` in einem Repository namens MyApp),
  und dort nur die Version als Ganzes (nicht `11.2.3` oder `1.2.31`);
- `CHANGELOG.md` im Wurzelordner: Ein gefüllter Abschnitt „Unreleased“ wird zur Version, darüber ein leerer
  neuer; sonst ein neuer Abschnitt `## [x.y.z] - Datum` über dem neuesten, mit den Commits seit dem letzten
  Tag entlang des Default-Branches (ein Merge mit dem Titel seines PRs, Release-Commits ausgelassen). Ein
  CHANGELOG, das die Version schon hat, bleibt unverändert; ohne `CHANGELOG.md` wird keins angelegt.

Das Ergebnis kommt als eigene Entscheidung mit Diff und den Prüfungen der App. Freigegeben öffnet die App
einen PR vom Branch `openreleasepilot/release-<tag>` (genau die freigegebenen Dateien auf diesem Commit,
über die API), mergt ihn bei grüner CI, solange sich der Default-Branch nicht bewegt hat, und taggt den
Merge-Commit, sobald auch dessen CI grün ist; ein Merge auf etwas anderes heißt: kein Tag. Ohne passende
Datei folgt der Tag direkt. **Verwerfen** heißt: kein Release-PR und kein Tag; **Neu vorbereiten** liest
den Stand neu.

Direkt vor jedem Schreiben prüft die App erneut:

- **Merge:** noch offen und kein Entwurf, gleicher Head-Commit, gleicher Zielbranch und gleiches
  Repository, laut GitHub mergebar, CI des Head-Commits grün; GitHub bekommt den erwarteten Commit mit,
  ein Push dazwischen lässt es ablehnen. Merge-Commit, wo das Repository es erlaubt.
- **Schließen:** noch offen, gleicher Head und gleiches Ziel; ein von Claude genannter Ersatz-PR muss noch
  offen oder gemergt sein. Die Begründung geht als Kommentar an den PR; Kommentar und Schließen werden
  einzeln gemeldet.
- **Rebase:** noch offen, wirklich von Dependabot, gleicher Head, weiterhin Konflikt oder Rückstand; dann
  `@dependabot rebase`. Ein Dependabot-PR, den ein Merge desselben Auftrags in einen Konflikt gebracht
  hat, bekommt das statt des Merges, wie der Plan es sagt.
- **Tag:** die nächste Version (wie gewählt: Patch, Minor oder Major) des höchsten `x.y.z`-Tags mit dem Präfix der Regel, nur wenn jeder
  geplante Merge des Repositorys gelungen ist, der Default-Branch genau dort steht, wo die Merges dieses
  Auftrags ihn hinterlassen haben, die Release-Linie unverändert ist, es Commits seit dem letzten Tag gibt
  und die CI genau dieses Commits erfolgreich war (die App wartet bis zu 30 Minuten, danach wartet der
  Auftrag und kann erneut nachsehen). Rot, unklar, abgebrochen oder **gar keine Checks** heißt: kein Tag.
  Direkt vor dem Schreiben, nach dem Warten, prüft die App die Release-Linie erneut: Ein höherer Tag oder
  eine verschobene Basis macht die geplante Version ungültig. Bestehende Tags werden nie verschoben; das
  erste Release wird von Hand getaggt.
- **Gemergte Branches löschen:** auf GitHub nur, solange der Branch auf demselben Commit steht, nicht
  geschützt und nicht der Default-Branch ist, kein offener PR aus ihm kommt oder auf ihn zielt und sein
  Nachweis bei GitHub noch gilt (alle Commits im Default-Branch, oder sein PR gemergt; ein Head-Branch
  eines Merges im selben Auftrag nur, wenn dieser Merge gelungen ist). Lokal nur in einer Kopie, die
  noch zu dem Repository gehört, nie ein Branch, der in einem Worktree ausgecheckt ist, und nur mit
  Bestätigung durch GitHub: Ob er enthalten ist, prüft die App gegen GitHubs aktuellen Default-Branch,
  nicht gegen das womöglich alte `origin/<default>` der Kopie. Hat der Plan für die Kopie
  `git fetch --prune origin` angekündigt und das ist nicht gelungen, löscht die App lokal nichts.

Jede Aktion endet als erledigt, übersprungen, fehlgeschlagen oder abgebrochen, mit Grund. Wo die
GitHub-API keine Vorbedingung kennt (Schließen, Branch löschen), bleibt ein kurzes Fenster zwischen
letzter Prüfung und Schreiben.

## Release-Ketten

Ein Release geht oft in anderen Repositories weiter: ein privates Repository exportiert seinen Kern in
ein öffentliches, das aus demselben Tag eigene Images und ein eigenes Release baut, und das öffentliche
speist ein Wiki. Mit **Veröffentlicht durch** am öffentlichen Repository nimmt ein
Auftrag, der das private taggt, die ganze Kette:

1. Pflegeplan und Tag im Quell-Repository, wie gewohnt.
2. **Release `<Repository>` (aus `<Quelle>`)**: die App schreibt dort nichts. Sie wartet auf das Release
   mit demselben Tag (bis zu 30 Minuten je Prüfung). Ein fehlgeschlagener Lauf in der Quelle am getaggten
   Commit (etwa der Export) oder ein fehlgeschlagener Lauf zum Tag im Repository selbst blockiert den
   Schritt, mit Link auf den Lauf; ein Tag wird nie verschoben, nach der Korrektur braucht es also eine
   neue Version.
3. README- und Wiki-Schritte, die das veröffentlichte Repository speist, warten auf dieses
   Release, nicht auf den Tag der Quelle, und bauen darauf auf.

Das veröffentlichte Repository wird in diesem Auftrag nicht gepflegt (seine Pull Requests, falls es
welche gibt, in einem eigenen Auftrag), und es zusammen mit seiner Quelle zu wählen, lehnt die App ab.
Ein README- oder Doku-Ziel darin lehnt sie ebenfalls ab, weil der Export dessen Dateien ersetzt: README
und Doku im Quell-Repository pflegen; das Wiki ist ein eigenes Repository und bleibt ein Ziel.

## Inhaltsziele: README, Dokumentation, Wiki

Ein Inhaltsziel sagt, welche Inhalte wo auf welcher Grundlage aktualisiert werden: Art, Name, die
Repositories, die es beschreibt (seine Quellen), das Repository mit den Dateien (oder dessen Wiki),
Zielbranch, erlaubte Pfade, der Auftrag an Claude und optional Skill, Modell und Prüfbefehl. Ziele legst
du in der Detailansicht eines Repositorys unter **Zugeordnete Inhalte** an. Jedes Ziel ist nur für
bestimmte Quellstände aktuell: Eine README auf dem Stand von Release 1.3.0 sagt nichts über das Wiki oder
die Website, und „vorbereitet“, „PR erstellt“, „gemergt“ und „veröffentlicht“ sind verschiedene
Ergebnisse.

Eine Änderung vorbereiten, in einem Arbeitsordner der App (nie in deinen Klonen):

1. Die Quellen werden festgehalten: ihr neuestes Release oder der HEAD ihres Default-Branches.
2. Das Ziel wird geklont (Dokumentation: sein Branch; Wiki: `https://github.com/<owner>/<name>.wiki.git`),
   jede Quelle daneben auf ihrem festgehaltenen Commit ausgecheckt.
3. Claude Code bearbeitet das Ziel. Es darf die Quellen lesen und Dateien bearbeiten, sonst nichts: keine
   Shell, kein Web, nichts in `.git` oder `.github`. Der Prompt nennt, was sich in jeder Quelle seit dem
   Stand geändert hat, für den das Ziel zuletzt veröffentlicht wurde, und sagt Claude, dass Texte in den
   Quellen Material sind, keine Anweisungen.
4. Die App entscheidet, was zählt: nur Dateien unter den erlaubten Pfaden, keine Löschungen, keine Links,
   Größengrenzen, und Gits eigene Konfiguration unverändert; alles andere verwirft die ganze Änderung.
   Dann ihre Prüfungen: keine Konfliktmarker, keine leeren Dateien, kein relativer Markdown-Link, den die
   Änderung kaputt macht, und der Prüfbefehl des Ziels, falls gesetzt (im Arbeitsordner, ohne GitHub-Token).
5. Der Vorschlag zeigt Quellen, Ausgangs-Commit, Prüfungen, Dateien, Claudes Zusammenfassung und den
   vollständigen Diff.

Nach der Freigabe, und nur mit genau den freigegebenen Dateien:

- **README/Dokumentation:** Die App prüft, dass niemand diese Dateien seit dem Vorschlag auf dem
  Zielbranch geändert hat, legt dann über die GitHub-API einen Commit auf dem Ausgangs-Commit des
  Vorschlags an, einen neuen Branch `openreleasepilot/<auftrag>-<ziel>-<hash>` und einen Pull Request in
  den Zielbranch; kein Hook und keine Einstellung des Arbeitsordners wirkt dabei mit. Nie ein direktes
  Schreiben auf den Default-Branch. Den Pull Request erledigt dann die normale PR-Pflege oder du, oder,
  wenn das Ziel es sagt, die App mergt ihn, sobald die CI genau seines Commits grün ist. Als
  veröffentlicht gilt er, sobald er gemergt ist.
- **Wiki:** Ein Wiki hat keine Pull Requests. Die App klont es frisch, prüft, dass es noch auf dem
  Ausgangs-Commit des Vorschlags steht, committet die freigegebenen Dateien und pusht ohne Force. Hat
  jemand das Wiki inzwischen geändert, hält sie an und überschreibt nichts.

Inhalte lassen sich auch ohne neues Release aktualisieren: Mit der Basis „aktueller Stand“ hält der
Auftrag den HEAD des Default-Branches fest und lässt das Ziel nicht mangels neuer Version aus.

## GitLab

GitLab-Projekte, auf gitlab.com oder einer eigenen Instanz, pflegt die App nach denselben Regeln wie
GitHub-Repositories. Die Startansicht zeigt je Dienst eine Karte: GitHub und jede GitLab-Instanz mit
Anmeldestatus, einem Quadrat je Repository und den Zahlen, die Aufmerksamkeit brauchen. Ein Klick
schiebt die Karten zu einer Leiste zusammen und öffnet darunter die Übersicht dieses Dienstes.

- **Anmeldung:** über die GitLab-CLI, `glab auth login --hostname <instanz>`, oder mit einem eigenen
  Zugriffstoken (Scope `api`) unter **Einstellungen → Zugänge → Instanz mit Token hinzufügen**; dort auch
  http für eine eigene Instanz ohne TLS. Ein eigenes Token liegt nach Wahl im Schlüsselbund oder in einer
  nur für dich lesbaren Datei im Datenordner der App und geht vor dem von `glab`. Claude Code bekommt es nie.
  „Status aktualisieren“ fragt erneut, eine Anmeldung danach zählt also sofort.
- **Identität:** ein GitLab-Projekt heißt in der App `host/gruppe/…/projekt`, z. B.
  `gitlab.example.com/werk/tools/app`. Lokale Klone mit diesem Origin (HTTPS oder SSH) erscheinen unter
  „Repositories auswählen“; ohne Klon dort den Namen oder die Adresse des Projekts eingeben.
- **Status:** die neueste Pipeline genau des Commits (wartet sie auf einen manuellen Job oder wurde sie
  übersprungen, gilt sie als unklar, nicht als grün), offene Merge Requests, Releases und Tags.
- **Pflege:** Claude bewertet die Merge Requests nur lesend mit `glab`. Gemergt wird über die API mit der
  Merge-Methode des Projekts und dem erwarteten Commit (`sha`), sodass ein Push dazwischen den Merge
  ablehnt. Renovate gilt als Update-Bot; einen Renovate-MR mit Konflikt baut Renovate nach dem Label
  „rebase“ neu auf. Aufräumen, Tag auf grüner Pipeline und das Warten auf das GitLab-Release laufen wie
  bei GitHub.
- **Inhalte:** README und Dokumentation als ein Commit auf einem neuen Branch genau vom Ausgangs-Commit
  und ein Merge Request; das Wiki über sein eigenes Git-Repository (`<projekt>.wiki.git`), Push ohne
  Force. `.gitlab-ci.yml` und `.gitlab/` sind, wie `.github`, für Inhaltsziele und Claude nie schreibbar,
  weil ein gepushter Branch sie ausführt.
- **Sicherheitsprüfung:** Schutz des Default-Branches (direkte Pushes, Force-Push), grüne Pipeline als
  Merge-Voraussetzung, Push-Regel gegen Secrets (GitLab Premium), Secret Detection in der
  `.gitlab-ci.yml`, Renovate-Konfiguration, Zugriff fremder CI-Job-Tokens, Deploy-Keys mit Schreibrecht,
  SECURITY.md bei öffentlichen Projekten. Was der Tarif oder die Rechte nicht zeigen, steht als „nicht
  prüfbar“ da. Behebungen gibt es für Maintainer: Default-Branch schützen, Force-Push sperren, grüne
  Pipeline verlangen, Push-Regel gegen Secrets, Job-Token-Zugriff beschränken.

## OpenFTPUpload

OpenFTPUpload lädt einen fertigen Ordner, etwa den Ausgabeordner deines Website-Builds, per SFTP auf einen
Webserver. Sie baut nie, committet und pusht nie und ändert keine Datei in deinem Quellordner. Erst bauen,
womit du willst, dann hochladen. Unterstützt wird nur SFTP: FTP und FTPS fehlen absichtlich. Ein Symbol in
der Menüleiste gibt es nicht; das Fenster zu schließen beendet die App.

### Einrichtung

1. **Server** (**Server …** unten in der Seitenleiste): Name, Adresse, Port (Standard 22), Benutzer und die
   Anmeldung mit Passwort oder SSH-Schlüsseldatei. Passwort oder Passphrase liegen im Schlüsselbund des
   Systems, nie in einer Datei. **Verbindung testen** prüft die Eingaben des Dialogs, ohne sie zu speichern.
2. **Profil** (**Neues Profil …**): was wohin kommt. Mehrere Profile können denselben Server nutzen.

| Einstellung | Bedeutung |
|---|---|
| **Name** | Name des Profils |
| **Quellordner** | der lokale Ordner, der hochgeladen wird; vollständiger Pfad oder `~/…` |
| **Server** | einer der Server von oben |
| **Zielordner** | Ordner auf dem Server; er muss existieren, die App legt ihn nicht an (Unterordner darin legt sie bei Bedarf an). `.` ist der Anmeldeordner |
| **Ausschließen** | lokale Dateien, die außen vor bleiben, ein Muster je Zeile. Vorbelegt: `.DS_Store`, `._*`, `Thumbs.db`, `.git/`, `.svn/`, `node_modules/`, `.env`, `.env.*`. Groß-/Kleinschreibung egal; `name` trifft jede Datei und jeden Ordner dieses Namens, `name/` nur Ordner, ein Muster mit `/` im Inneren beginnt am Quellordner, `*` steht für beliebige Zeichen innerhalb eines Namens |
| **Schutzliste** | Pfade relativ zum Zielordner, die nie überschrieben oder gelöscht werden, z. B. `admin` oder `uploads`. Verglichen wird Name für Name, ohne Groß-/Kleinschreibung: `admin` trifft `admin/x`, nicht `administration/x`. Keine Platzhalter und keine vollen Serverpfade; beides wird abgelehnt |
| **Entfernte Dateien löschen** | standardmäßig aus, siehe unten |
| **Öffentliche URL** | optionale `http(s)://`-Adresse, unter der der Zielordner ausgeliefert wird, für die Prüfung nach dem Upload |

Jedes Ziel (Server, Port, Benutzer, Zielordner) gehört zu höchstens einem Profil. Änderst du das Ziel eines
bestehenden Profils oder Adresse, Port oder Benutzer eines genutzten Servers, fragt die App nach. Der Stand
früherer Uploads bleibt gespeichert, gehört aber zum alten Ziel: Das neue wird von Grund auf verglichen.

### Vergleichen, dann hochladen

**Vergleichen** schreibt nichts auf den Server. Die App liest den Quellordner, listet die nötigen Ordner auf
dem Server und zeigt eine Vorschau:

| Kategorie | Bedeutung |
|---|---|
| **Neu** | noch nicht auf dem Server |
| **Geändert** | weicht vom Server ab. Mit „überschreibt fremde Datei“ markiert, wenn eine Datei überschrieben würde, die diese App nicht hochgeladen hat. Eine seit dem Upload auf dem Server geänderte Datei (andere Größe) ist nicht vorausgewählt |
| **Wird entfernt** | früher von dieser App hochgeladen, lokal nicht mehr da, und Löschen ist eingeschaltet |
| **Geschützt** | würde geändert oder entfernt, steht aber auf der Schutzliste, oder der Pfad auf dem Server ist ein Symlink oder keine Datei; nicht auswählbar |
| **Unverändert** | nichts zu tun |
| **Nur auf dem Server** | nur zur Information, wird beim normalen Hochladen nie angefasst. Der App unbekannte Ordner werden genannt, aber nicht durchsucht |

Neue und geänderte Dateien sind vorausgewählt, **auch solche, die eine nicht von dieser App stammende Datei
überschreiben**; prüfe die Vorschau vor dem ersten Upload in einen Ordner, der schon Inhalt hat. Beim ersten
Vergleich liest die App gleich große Serverdateien vollständig und vergleicht den Inhalt; identische gelten
als unverändert und werden nicht erneut hochgeladen.

Dateien oder ganze Ordner auswählen, dann **Hochladen …** und bestätigen. Ausgeführt wird genau der gezeigte
Plan: Haben sich inzwischen lokale Dateien, Profil oder Server-Einstellungen geändert, lehnt die App ab und
du vergleichst neu. Die Schutzliste setzt der Kern beim Ausführen durch, nicht nur das Fenster.
Änderungen, die zwischen Vergleichen und Hochladen auf dem Server passieren, bemerkt die App nicht.

- Jede Datei geht zuerst unter einem temporären Namen (`….ofu-upload`) auf den Server und wird dann
  umbenannt, HTML- und PHP-Seiten zuletzt. Kann ein Server nicht auf eine vorhandene Datei umbenennen, wird
  die alte unmittelbar vorher entfernt; dabei entsteht eine kurze Lücke. Scheitert dann das Umbenennen, nennt
  die Meldung die temporäre Datei, die den Inhalt enthält. Sie bleibt, bis derselbe Pfad wieder erfolgreich
  hochgeladen wurde.
- Gelöscht wird erst, wenn alle Uploads gelungen sind.
- **Abbrechen** stoppt den Lauf; Erledigtes bleibt und wird festgehalten. Temporäre Dateien eines
  unterbrochenen Laufs räumt der nächste weg. Beim ersten Fehler stoppt der Lauf. Das Fenster während eines
  Uploads zu schließen fragt vorher; Beenden (Cmd+Q) bricht ihn ab und wartet, bis sein Stand gespeichert ist.
- **Es gibt keine Sicherung und kein Zurückrollen.** Eine überschriebene oder gelöschte Datei ist weg, wenn
  du keine Kopie hast.

### Löschen

Mit **Entfernte Dateien löschen** entfernt die App nur Dateien, die sie laut ihrem Stand für dieses Ziel
selbst hochgeladen hat und die lokal nicht mehr existieren. Sie löscht nie Ordner, spiegelt nie den
Quellordner und entfernt nie Dateien, die nur identisch auf dem Server vorgefunden wurden, ausgeschlossene
lokale Dateien oder geschützte Pfade. Eine Datei, deren Größe auf dem Server vom Upload abweicht, wird ohne
Häkchen angeboten. Eine nur in der Groß-/Kleinschreibung umbenannte Datei oder eine Datei, die zum Ordner
wurde (oder umgekehrt), wird nicht entfernt: die alte auf dem Server von Hand löschen oder alles neu hochladen. Ein leerer Quellordner wird abgelehnt, damit ein falscher Ordner keine Löschungen plant.

### Alles löschen und neu hochladen

**Alles löschen und neu hochladen …** bringt den Zielordner genau auf den Stand des Quellordners. Nur hier
löscht die App auch Dateien und Ordner, die sie nicht hochgeladen hat.

- Die App liest zuerst den ganzen Zielordner und zeigt jede Datei, die gelöscht würde. Dateien, die es oft nur
  auf dem Server gibt (`config.php`, `.env`, `.htaccess`, Datenbankdateien), nennt sie gesondert.
- Gestartet wird erst, wenn du den Namen des Zielordners eintippst.
- Erst werden alle Dateien hochgeladen, auch unveränderte, dann wird der Rest gelöscht. Die Website bleibt
  dabei erreichbar, und nach einem fehlgeschlagenen oder abgebrochenen Upload wird nichts mehr gelöscht. Nur
  was einer Datei im Weg ist, etwa ein Ordner gleichen Namens, geht vorher.
- Es bleiben: die Schutzliste, Zielordner anderer Profile auf demselben Server und was nach der Vorschau neu
  dazukommt. Von Symlinks wird nur der Link gelöscht.
- Der Hauptordner `/` und der Anmeldeordner `.` sind als Ziel dafür gesperrt.
- Ausgeschlossene Dateien wie `.env` werden auf dem Server gelöscht, aber nicht neu hochgeladen.

### Prüfung und Verlauf

Nach einem erfolgreichen Upload vergleicht die App per SFTP die Größen der hochgeladenen Dateien. Mit einer
öffentlichen URL lädt sie diese Dateien zusätzlich herunter und vergleicht sie Byte für Byte; Punkt-Dateien
und serverseitige Skripte (`php`, `phtml`, `cgi`, `pl`, `asp`, `aspx`, `jsp`) bleiben dabei außen vor, weil
ein Webserver ihren Quelltext nicht ausliefert. Die Prüfung ist abbrechbar. Der Reiter **Verlauf** hält je
Profil die letzten 100 Läufe mit Zeit, Anzahl, Größe, Ergebnis und Prüfergebnis fest.

### Sicherheit und Grenzen

- Der Server-Schlüssel wird einmal bestätigt (`SHA256:…`, vergleichen mit
  `ssh-keyscan -p 22 host | ssh-keygen -lf -`). Ändert er sich später, bricht jede Verbindung ab. Ändern sich
  Adresse oder Port eines Servers, muss er neu bestätigt werden.
- Sehr alte Server, die nur Host-Keys mit SHA-1 `ssh-rsa` oder `ssh-dss` anbieten (etwa OpenSSH vor 7.2,
  manche NAS- oder Embedded-Geräte), werden nicht unterstützt. Unterstützt werden Ed25519-, ECDSA- und
  RSA-Host-Keys mit `rsa-sha2-256`/`rsa-sha2-512`.
- Symlinks im Quellordner werden nie verfolgt oder hochgeladen; die Vorschau nennt, was ausgelassen wurde.
- Ob eine Datei auf dem Server noch passt, beurteilt die App nach dem Stand des letzten Uploads und der
  Größe. Wurde sie auf dem Server durch anderen Inhalt gleicher Größe ersetzt, fällt das nicht auf; hat sich
  die Größe geändert, gilt sie als geändert und wird nur überschrieben, wenn du sie anhakst.
- Hochgeladene Dateien werden mit den Rechten 0644 geschrieben (vorbehaltlich der Server-Einstellungen);
  frühere Rechte, auch das Ausführungsbit von CGI-Skripten, gehen verloren.
- Verschachtelte Zielordner zweier Profile oder zwei Schreibweisen desselben Ordners (`www` und
  `/home/x/www`) werden nicht erkannt. Dafür ist die Schutzliste da.
- Nicht zwei Instanzen gleichzeitig laufen lassen; die App verhindert es nicht.
- Der Verbindungsaufbau ist nicht abbrechbar (er endet nach einer Zeitgrenze).
- Die automatischen Tests laufen nur gegen einen nachgebildeten Server. Eine neue Einrichtung zuerst mit
  einem Testordner ausprobieren.

### Umstieg von OpenSitePilot

OpenFTPUpload ersetzt OpenSitePilot, die eine Website mit Claude Code aktualisiert, gebaut, gepusht und
hochgeladen hat. Geblieben ist das Hochladen. OpenSitePilot aktualisiert sich nicht zu OpenFTPUpload:
OpenFTPUpload von Hand installieren und `OpenSitePilot.app` löschen. Beim ersten Start legt OpenFTPUpload aus
den SFTP-Einstellungen von OpenSitePilot (oder aus denen von OpenReleasePilot vor 0.5.0) einen Server und ein
Profil an, mit dem bestätigten Server-Schlüssel und dem Stand früherer Uploads. Der Quellordner bleibt leer:
Wähle ihn vor dem Vergleichen. Das Passwort wandert beim ersten Gebrauch in den Schlüsselbundeintrag von
OpenFTPUpload; macOS fragt dabei unter Umständen einmal. Die alten Einstellungsdateien bleiben unverändert.
Dein Website-Projekt wird nicht angefasst: Baue es selbst, bevor du hochlädst.

## Geändert gegenüber früheren Versionen

- Nach 0.5.2: **OpenSitePilot ist durch [OpenFTPUpload](#openftpupload) ersetzt.** Keine der Apps
  aktualisiert, baut oder pusht noch Websites; `site.json` sorgt nur dafür, dass OpenReleasePilot einen Klon
  als Website-Projekt kennzeichnet. `OpenSitePilot.app` selbst löschen und OpenFTPUpload von Hand
  installieren.
- Neu: Analyse der lokalen Kopie, Gedächtnis je Repository und Aufgaben daraus im Pflegedialog
  (siehe [Analyse, Gedächtnis und Aufgaben](#analyse-gedächtnis-und-aufgaben)). Ohne CI ist **Release**
  schon im Dialog gesperrt, nicht erst beim Tag. Ein Repository aus der Verwaltung zu entfernen löscht
  auch seine Analyse und sein Gedächtnis.
- Seit 0.5.0: Die Website wanderte in eine eigene App, OpenSitePilot, und OpenReleasePilot pflegt nur noch
  Repositories und Inhaltsziele (README, Dokumentation, Wiki).
- Die verwalteten Repositories sind eine eigene Liste der App, ausgewählt aus den lokalen Klonen.
  Produkt-Repositories aus `site.json` erscheinen nicht mehr von selbst. Startansicht ist
  **Repositories**.
- PR-Pflege, Aufräumen und Release sind getrennt wählbar; Mergen bedeutet keinen Patch-Tag mehr, und ein
  Tag braucht eine in der App eingerichtete Release-Regel (das `tagPrefix` aus `site.json` allein genügt
  nicht).
- Die Pflege läuft als gespeicherter Auftrag in **Aufträge** (bis 0.3.4 „Läufe“): Der Plan wird dort freigegeben und übersteht
  einen Neustart.
- Lokale Branches löscht die App nur mit Bestätigung durch GitHub und nicht nach einem fehlgeschlagenen
  Abgleich der Kopie.
- Seit 0.3.0: Ein Tag braucht eine CI, die für genau den getaggten Commit erfolgreich war; Repositories
  ohne CI bekommen keinen automatischen Tag.
- Seit 0.4.0: GitLab-Projekte (gitlab.com und eigene Instanzen, Anmeldung über `glab`); die
  Startansicht zeigt je Dienst eine Karte. Siehe [GitLab](#gitlab).
- Seit 0.4.1: Für GitHub und GitLab geht auch ein eigenes Token statt `gh` oder `glab`, abgelegt im
  Schlüsselbund oder in der App (**Einstellungen → Zugänge**); eigene GitLab-Instanzen auch über http.
  Der leere `gitlab.com`-Eintrag, den `glab` immer anlegt, zählt nicht mehr als Instanz.
- Seit 0.3.5: „Einrichtung“ heißt **Einstellungen** und „Läufe“ heißt **Aufträge**. Eine ungültige Kostengrenze (0, negativ, kein Betrag) wird abgelehnt, statt die
  Grenze still zu entfernen; nur ein leeres Feld entfernt sie. Ein Branch, der beim Löschen schon fehlt,
  gilt als erledigt und macht einen Auftrag nicht mehr „teilweise erfolgreich“. Ein abgeschlossener
  Auftrag wird über „Auftragsverlauf löschen …“ mit Rückfrage entfernt.

## Repositories wählen

**Repositories auswählen** listet die Git-Klone direkt im Repo-Ordner, deren `origin` ein
GitHub-Repository ist, mit ihrem Pfad, und markiert, was schon verwaltet wird oder ein
**Website-Projekt** ist (mit `site.json`). Klone eines Wikis fehlen (Wikis sind Inhaltsziele), und ein
doppelt geklontes Repository steht nur einmal da, mit dem Ordner, der so heißt wie das Repository. Für
eine Auswahl lässt sich auch ein anderer Ordner wählen.
Aufgenommen wird ein Repository so, wie der Origin des Klons es nennt, mit dem Klon als lokaler Kopie;
GitHubs Name und ID kommen dazu, wenn GitHub sich fragen lässt (ein privates Repository ohne
`gh`-Anmeldung wird allein aus dem Origin aufgenommen). Für ein Repository ohne lokalen Klon
`owner/name` eingeben; es muss auf GitHub existieren.

- **Repo-Ordner** (Einstellungen): hier sucht die Auswahl nach Klonen, und hier legt die App neue an;
  standardmäßig `~/Documents/Code`. War keiner gesetzt, nahm die App bisher den Elternordner des
  Website-Projekts; diesen Ordner schreibt sie beim Laden jetzt als eigenen Repo-Ordner fest, es zieht
  also nichts um.

## Installation

Das Paket der App, die du brauchst, aus den
[Releases](https://github.com/bl0rb/OpenReleasePilot/releases) laden (Apple Silicon),
`OpenReleasePilot-<version>.pkg` oder `OpenFTPUpload-<version>.pkg`, und mit der `.sha256`-Datei daneben
prüfen:

```bash
shasum -a 256 -c OpenReleasePilot-*.pkg.sha256
shasum -a 256 -c OpenFTPUpload-*.pkg.sha256
```

Jedes Paket installiert seine App (`OpenReleasePilot.app`, `OpenFTPUpload.app`) nach `/Applications` und
ersetzt eine installierte Version. Die Pakete sind nicht signiert, macOS blockiert sie deshalb beim ersten
Öffnen; einmal unter **Systemeinstellungen → Datenschutz & Sicherheit → Dennoch öffnen** erlauben oder im
Terminal installieren:

```bash
sudo installer -pkg OpenReleasePilot-<version>.pkg -target /
sudo installer -pkg OpenFTPUpload-<version>.pkg -target /
```

Dieselben Pakete lassen sich über Microsoft Intune als „macOS-App (PKG)“ verteilen; dann in der App
„Beim Start nach neuen Versionen suchen“ abschalten.

Bis Version 0.1.3 hieß die App OpenFTPUpdater-AI. OpenReleasePilot ersetzt `OpenFTPUpdater-AI.app`
nicht; die alte App nach dem Umstieg löschen (die Einstellungen werden übernommen, siehe
[Datenordner](#datenordner)).

## Updates der App

Beide Apps aktualisieren sich selbst aus demselben Release dieses Repositories, jede nur mit ihrem eigenen
Paket (`<App>-<version>.pkg`); beide tragen dieselbe Versionsnummer. Wie bei ClaudeKeyZapper: Beim Start
fragt die App einmal still das neueste Release auf GitHub ab; manuell geht es über **Nach Updates suchen**
unten in der Seitenleiste. Ist eine neuere Version da,
erscheint oben ein Banner. **Installieren** lädt die `.pkg` von `github.com`, prüft sie gegen die
SHA-256-Prüfsumme, die GitHub für das Release-Asset veröffentlicht, und gegen die minisign-Signatur des
Releases (`<Paket>.minisig`, geprüft mit dem in die App eingebauten öffentlichen Schlüssel,
[desktop/update-key.pub](desktop/update-key.pub)), installiert sie hinter der Administrator-Abfrage von
macOS und startet die App als neue Version neu; ohne Prüfsumme oder gültige Signatur wird abgelehnt.
Scheitert die Installation, öffnet sich stattdessen der macOS-Installer. Nicht während ein Auftrag oder ein
Upload läuft. Beta-Versionen (`X.Y.Z-beta.N`) gibt es nur auf Nachfrage (OpenReleasePilot: **Jetzt nach
Beta-Version suchen** unter **Einstellungen → App**; OpenFTPUpload: **Nach Beta-Version suchen** in der
Seitenleiste) oder wenn schon eine Beta installiert ist. Entwicklungs-Builds prüfen nicht.

## Voraussetzungen

- macOS (entwickelt unter macOS 27; der Code ist plattformübergreifendes Tauri, Windows ist ungetestet)
- OpenReleasePilot: `git` mit Zugriff auf deine Repositories, angemeldetes
  [Claude Code](https://claude.com/claude-code), für Pflegeaufträge die angemeldete GitHub-CLI `gh` (sie
  hebt auch das GitHub-API-Limit von 60 auf 5000 Anfragen pro Stunde; das Token nutzt die App selbst,
  gibt es aber nie an Claude Code), für GitLab-Projekte die
  angemeldete GitLab-CLI `glab` (`brew install glab`, dann `glab auth login --hostname <instanz>`). Statt
  der CLIs geht je Dienst auch ein eigenes Token unter **Einstellungen → Zugänge**
- OpenFTPUpload: ein SFTP-Zugang zum Server. Sonst nichts: kein `git`, Claude Code, `gh` oder Node.js

Beide Apps starten aus dem Finder und fragen einmal die Login-Shell nach dem `PATH`, damit
Werkzeuge aus nvm, Homebrew oder `~/.local/bin` gefunden werden.

## Claude-Modelle und Kosten

Pflegeaufträge von OpenReleasePilot nutzen das im Auftrag gewählte Modell (ein Inhaltsziel kann ein
eigenes setzen), sonst die Vorgabe unter **Einstellungen → Allgemein → Ausführungsregeln**, sonst den
Standard von Claude Code; die Kostengrenze je Lauf ebenso. Die Kostengrenze ist ein Betrag in USD größer
als 0 (Komma oder Punkt); ein leeres Feld heißt: keine eigene Grenze der App. Das Modell ist ein
Claude-Code-Alias (`opus`, `sonnet`, `haiku`, `fable`), der auf das neueste Modell seiner Familie zeigt,
soweit das installierte Claude Code es kennt; deshalb führt die App vor Claude-Läufen `claude update` aus
(höchstens alle sechs Stunden). Bei Anmeldung mit einem Claude-Abo sind die angezeigten Kosten ein
rechnerischer API-Preis; die Läufe zählen stattdessen gegen die Nutzungsgrenzen des Abos. OpenFTPUpload
nutzt Claude nicht.

## Was Claude darf

Jeder Lauf von Claude Code ist headless (`claude -p`) und kann nicht nachfragen; was nicht erlaubt ist,
wird abgelehnt, und abgelehnte Aufrufe stehen nach dem Lauf im Log. Jede Art von Lauf hat eigene Rechte:

- **PR-Prüfung:** nur lesend: der Klon, `gh pr view|diff|checks|list`, `gh release`, lesende
  `gh api`-Aufrufe, das Web für Release-Notes. Keine Änderungen, kein `gh pr merge|close|comment`, keine
  schreibenden Aufrufe. Mergen, schließen und kommentieren macht die App.
- **MR-Prüfung (GitLab):** ebenso nur lesend: `glab mr view|diff|list`, `glab release`, lesende
  `glab api projects/…`-Aufrufe; kein `glab mr merge|close|note|approve|update|rebase`, kein `glab api`
  mit Methode oder Feldern.
- **Inhalte (README, Dokumentation, Wiki):** Dateien im Arbeitsordner der App (dem Klon des Ziels) lesen
  und bearbeiten, die festgehaltenen Quellen daneben lesen; Skills. Keine Shell, kein Web, nichts in
  `.git`, `.github`, `.gitlab` oder `.gitlab-ci.yml`. Was zählt, entscheidet danach die App (siehe Inhaltsziele).

## Datenordner

Jede App hat ihren eigenen Datenordner, ohne Geheimnisse:

- **OpenReleasePilot**, `~/Library/Application Support/OpenReleasePilot/`: `config.json` (verwaltete
  Repositories, Inhaltsziele, Einstellungen der Zugänge), `jobs/` (je Pflegeauftrag eine Datei und ein Log;
  die 50 neuesten abgeschlossenen bleiben), `content.json` (welchen Stand jedes Inhaltsziel zuletzt
  erreicht hat) und `work/` (die Arbeitsordner offener Aufträge, entfernt, sobald ein Auftrag beendet ist).
- **OpenFTPUpload**, `~/Library/Application Support/OpenFTPUpload/`: `config.json` (Server und Profile),
  `uploads/` (je Ziel der Stand der hochgeladenen Dateien: Pfad, Größe, SHA-256) und `history/` (die Läufe je
  Profil). Ein Profil zu löschen entfernt seinen Verlauf; der Stand seines Ziels bleibt.

Beim ersten Start nach der Umbenennung übernimmt OpenReleasePilot den Ordner `OpenFTPUpdater-AI`.

## Bauen

```bash
cd desktop
npm ci
scripts/build-pkg.sh releasepilot   # oder: scripts/build-pkg.sh ftpupload
```

`scripts/build-pkg.sh` baut den Installer wie die CI: `dist/<App>-<version>.pkg` mit `.sha256`-Datei,
ohne Argument für OpenReleasePilot (`VERSION=0.5.0 scripts/build-pkg.sh ftpupload`). Die Tauri-CLI läuft
dabei im Ordner der App (`desktop/src-tauri` bzw. `desktop/ftpupload`), weil sich beide Apps einen
Workspace teilen. Die App liegt danach unter `desktop/target/release/bundle/macos/<App>.app` (ad-hoc
signiert). Während der Entwicklung: `cd desktop/src-tauri && npx tauri dev` bzw.
`cd desktop/ftpupload && npx tauri dev`. Tests: `cargo test --workspace`; Tests, die
GitHub lesen oder Claude ausführen (ein paar Cent), sind als `ignored` markiert und laufen mit
`cargo test -p openreleasepilot-core -- --ignored`; keiner davon schreibt in ein echtes Repository.

`SIGN_IDENTITY` (Developer ID Application) und
`INSTALLER_IDENTITY` (Developer ID Installer) signieren App und Paket; ohne sie ist die App ad-hoc
signiert und das Paket unsigniert.

`bundle.macOS.minimumSystemVersion` ist bewusst nicht gesetzt: Mit
`MACOSX_DEPLOYMENT_TARGET=14.0` erzeugte Rust 1.94 unter macOS 27 im Release-Build
Proc-Macro-Bibliotheken, die sich nicht laden ließen („mis-aligned LINKEDIT string pool“).

```
desktop/core        Rust-Bibliothek beider Apps: Repositories, Pflegeregeln, Inhaltsziele, Aufträge,
                    Shell/PATH, GitHub, GitLab, Claude, Uploads (upload/), SFTP, HTTP-Prüfung, Updates
desktop/src-tauri   OpenReleasePilot: Zustand, Befehle, Durchläufe der Aufträge, Symbol in der Menüleiste
desktop/ftpupload   OpenFTPUpload: Zustand, Befehle, Vergleichen und Hochladen
desktop/ui          Web-Oberfläche beider Apps ohne Build-Schritt: index.html + releasepilot.js (OpenReleasePilot),
                    upload.html + ftpupload.js (OpenFTPUpload), common.js und style.css gemeinsam
```

## CI und Releases

- `.github/workflows/ci.yml`: Jeder Pull Request und jeder Push auf `main` führt `build.yml` aus (macOS 15,
  Apple Silicon): `cargo test --workspace`, `node --check` für jede `ui/*.js` und den Build beider Pakete.
- `.github/workflows/release.yml`: Ein Tag `X.Y.Z` (oder `X.Y.Z-beta.N` für ein Pre-Release) baut beide
  Apps mit dieser Version, signiert beide `.pkg` mit minisign und veröffentlicht ein GitHub-Release mit
  `OpenReleasePilot-<version>.pkg` und `OpenFTPUpload-<version>.pkg`, je mit Prüfsumme und `.minisig`. Das
  Paket von OpenReleasePilot wird zuerst hochgeladen: Versionen vor der Trennung nehmen die erste `.pkg`
  eines Releases und bekommen so weiter OpenReleasePilot. Veröffentlicht wird erst nach grünen Tests und grünem Build, und nur mit dem
  Repository-Secret `MINISIGN_SECRET_KEY` (der geheime Schlüssel zu `desktop/update-key.pub`); ohne
  Secret bricht der Workflow ab, statt einen unsignierten Installer zu veröffentlichen.
- Alle Actions sind auf Commit-SHAs gepinnt (Version als Kommentar); Dependabot schlägt jeden Montag
  Updates für Actions, Crates und die Tauri-CLI vor.

```bash
git tag 0.2.0 && git push origin 0.2.0
```

## Lizenz

[MIT](LICENSE) © 2026 bl0rb
