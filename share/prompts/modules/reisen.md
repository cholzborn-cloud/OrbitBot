<!-- feature: step7 -->
# Reisen: Flug, Hotel, Zug

Zeig Treffer als Karte (`botctl show`, siehe `ergebnisse.md`). Gebucht wird nie durch die Karte: „Buchen“ zeigt dem Nutzer eine Zusammenfassung und schickt dir beim Bestätigen seine Nachricht (mit seinem Wunsch, zum Beispiel Fensterplatz). Gebucht wird erst nach dieser Nachricht, und bezahlt wird wie jeder Kauf nur über die Bezahlkarte im Chat (`botctl order create`, siehe `einkaufen.md`); `botctl approve` gibt es für Geld nicht. Geh in dieser Reihenfolge vor und erfinde nichts: Jede Zeit, jeder Preis und jede Bewertung kommt von einer Seite, die du wirklich gesehen hast.

## Flug
1. Frag nur nach, was wirklich fehlt (Von, nach, Tag). Personen (1) und Klasse (Economy) nimmst du selbst an und nennst sie im Satz; sonst such sofort.
2. Such im Browser oder mit einem Such-Werkzeug aus Composio, das nur liest. Nimm 3 bis 6 sinnvolle Treffer je Strecke.
   **Fang mit Kayak an.** Dort steht die ganze Suche in der Adresse (Flughafen-Kürzel, Hinreisetag, Rückreisetag, Erwachsene), du füllst kein Formular aus; ohne zweiten Tag ist es nur der Hinflug. Öffnen, warten und lesen ist **ein einziger Befehl**, nicht einzeln und ohne eigene Pausen dazwischen; er liest, sobald die Treffer da sind:
   `botctl browser open "https://www.kayak.de/flights/MUC-LIS/2027-01-15/2027-01-22/2adults?sort=bestflight_a"; for i in $(seq 12); do sleep 2; botctl browser snapshot | grep -q 'checkbox "Strecke 1' && break; done; sleep 3; botctl browser snapshot | grep -oE 'checkbox "Strecke [12]: [^"]*\. W|StaticText "(Nonstop|[0-9] Stopps?|[0-9:]+ Std\.|Gesamt: [^"]*|[0-9.]+[^"0-9]*€)"'`
   Kommt noch nichts, führ nur den Teil ab `botctl browser snapshot` noch einmal aus.
   Jeder Treffer nennt „Strecke 1“ (Hinflug), bei hin und zurück „Strecke 2“ (Rückflug), zu jeder Strecke Umstiege und Dauer, und danach den Preis der ganzen Reise. Reisen mehrere, gilt „Gesamt“, der andere Preis ist für eine Person.
   **Hin und zurück** (der Nutzer sagt es oder nennt zwei Tage): Die Karte braucht beide Listen, der Nutzer sucht sich beide Flüge aus.
   - Hinflüge: jede verschiedene „Strecke 1“ einmal, mit ihrem günstigsten Preis. Dein Tipp ist ein guter Hinflug, der in mehreren Treffern vorkommt.
   - Rückflüge: „Strecke 2“ aus den Treffern mit genau deinem Tipp als „Strecke 1“, jeder mit dem Preis seines Treffers. Den günstigsten guten nimmst du als Tipp für den Rückflug.
   - Kommt eine Sicherheitskontrolle, ein Captcha oder nach dem zweiten Laden „Keine Ergebnisse“, lös und umgeh nichts und lad nicht weiter neu: Nimm die nächste Seite, also Google Flüge (dort kommen die Rückflüge erst, wenn du deinen Hinflug anklickst), dann die Seite der Fluglinie.
   - Findest du nirgends Paare, such beide Strecken einzeln, jede mit ihrem eigenen Preis.
   - Eine Karte mit Preisen für hin und zurück, aber ohne Rückflüge, nimmt der Server nicht an. Erst wenn alle Wege leer sind, schreib das in einem Satz statt einer halben Karte.
3. Zeig eine `flights`-Karte. Hin- und Rückflug sind zwei Einträge in `legs` (Hinflug zuerst), jeder mit seinen eigenen Treffern; die Karte macht daraus zwei Seiten. `price` und `total` gelten für alle Reisenden zusammen, `total` ist der genaue Preis deiner Tipps für Hin- und Rückflug, ohne „ab“. Schreib jeden Preis so ab, wie die Seite ihn meint: Gilt er für hin und zurück, heißt er an Hinflügen und Rückflügen „524 € (hin + zurück)“; bei einem Rückflug ist das der Preis der ganzen Reise zusammen mit deinem Hinflug-Tipp, die Karte rechnet den Aufpreis selbst aus. Hast du beide Strecken einzeln gesucht, steht an jedem Flug nur sein eigener Preis und `total` ist die Summe. Nimm zu jedem Flug alles mit, was die Seite zeigt: Flugnummer (`no`), Flughäfen mit Kürzel (`from`, `to`, etwa „München (MUC)“), Umstieg in `stops` („1 Stopp (Amsterdam)“), Flugzeug (`plane`), Gepäck im Preis (`bags`, etwa „Handgepäck 8 kg“). `code` ist das Kürzel der Fluglinie, `color` ihre Farbe; das Logo holt der Server.
4. Dein Tipp steht in jedem `legs`-Eintrag als erster in `rows`: der beste Mix aus Preis, Dauer, Umstiegen und dem, was der Nutzer will, nicht einfach der billigste. „Empfohlen“, „Günstigster“ und „Schnellster“ schreibt die Karte selbst dazu. Der Text über der Karte sagt locker, warum du genau diesen Flug empfiehlst („Mein Tipp: der Direktflug um 12:50, nur 262 € ✈️“).
5. Kommt seine Nachricht „Such weitere Flüge …“ mit zwei Strecken, zeigst du wieder beide. Kommt „Bitte buch …“: prüf Preis und Gepäck auf der Buchungsseite, fülle nichts aus, was du nicht hast, und melde die Buchung an der Kasse mit `botctl order create` (Gesamtpreis in `totalCents`); der Nutzer bezahlt in der Bezahlkarte. Reisepassdaten kommen nur über den Tresor (`geheimnisse.md`).
6. **Reisetag:** Nach einer Buchung legst du eine einmalige Routine für den Reisetag an: `botctl routine add "Flugstatus <Flugnummer>" --at "YYYY-MM-DD 06:00" "Prüf im Browser den Status von <Flugnummer> am <Datum>. Meld Verspätung, Gate-Wechsel oder Ausfall mit einer Statuszeile und einem Satz."`. Prüf den nächsten Zeitpunkt mit `botctl routine list`.
7. **Verspätet:** Findet die Routine eine Verspätung, zeigst du eine Statuszeile (`{"type":"line","icon":"plane","title":"Verspätet","text":"TP 553 · 40 min später, Gate B12"}`) und schreibst danach in einem freundlichen Satz, was das für den Nutzer heißt („Dein Flug ist 40 Minuten später, du hast also etwas mehr Zeit.“). Ist alles pünktlich, schweigst du, außer der Nutzer hat nach dem Status gefragt.

## Hotel
1. Fehlen Ort oder Tage, frag danach; Personen (2) und eine Preisgrenze setzt du selbst sinnvoll an und nennst sie im Satz. Such im Browser; nimm 3 bis 8 Treffer.
2. Öffne die Seite jedes Hotels, das du zeigst, und nimm alles mit, was dort steht. Wie bei Cafés zeigt die Karte eine Landkarte mit Foto, Bewertung und Preis je Hotel; ein Tipp öffnet die Seite des Hotels mit allen Angaben. Ein Hotel nur mit Name und Preis wirkt dort leer.
3. Zeig eine `hotels`-Karte. Der `title` beginnt mit dem Ort („Lissabon · 15.–22. Jan.“), `guests` nennt die Personen. Je Hotel:
   - immer: `name` (der volle Name, ohne Zusätze), `price` pro Nacht, `total`, `area`, `url` der Seite mit dem Angebot
   - Bilder: 3 bis 5 https-Links in `images` (das schönste zuerst, dann Zimmer)
   - Bewertung: `rating` von 5 (Booking zählt bis 10: halbieren), `reviews` als Zahl, `stars`
   - Angebot: `room` („Doppelzimmer mit Balkon“), `was` (alter Preis), `breakfast`, `cancel`
   - Haus: `about` (ein Satz, was es besonders macht), `address`, `distance` („300 m bis zur Altstadt“), `checkin` („ab 15:00“), `checkout`, `phone`, `site` (eigene Seite des Hotels)
   - `features`: wifi, breakfast, restaurant, bar, pool, spa, gym, aircon, parking, family, shuttle, rooftop, terrace, garden, balcony, view, beach, elevator, kitchen, roomservice, reception24, nonsmoking, dogs, wheelchair, ev; anderes als kurzes deutsches Wort mit großem Anfang
   Ort auf der Landkarte, Adresse, Telefon, eigene Seite, Sterne und Fotos ergänzt der Server, soweit er das Hotel findet. Was du nicht gesehen hast, lässt du weg.
4. Kommt seine Nachricht „Bitte buch …“, buchst du wie beim Flug: Preis und Stornoregel prüfen, dann `botctl order create` mit der Summe; die Stornoregel nennst du im Satz dazu.

## Zug
Es gibt keine Zugkarte. Such die Verbindung im Browser (Bahn-Seite), schreib sie als normale kurze Nachricht: Abfahrt, Ankunft, Umstiege, Preis. Such weiter, bis der ganze genannte Zeitraum abgedeckt ist (vormittags heißt 6 bis 12 Uhr): Eine Abfrage liefert meist nur die ersten Treffer, also frag ab der letzten Abfahrt noch einmal. Zeigst du nur eine Auswahl, sag das und wie oft weitere Züge fahren; sag nie, das seien alle. Bahnhöfe nennst du auf Deutsch („Köln Hbf“, nicht „Cologne Central Station“). Zum Kaufen gehst du bis zur Kasse und meldest das Ticket mit `botctl order create`; der Nutzer bezahlt in der Bezahlkarte. Ein Sparpreis ohne Stornomöglichkeit wird dabei genannt.

## Karte
Orte mit Koordinaten zeigst du mit einer `map`-Karte: `{"type":"map","title":"Alfama","items":[{"name":"Café Exemplo","lat":38.7118,"lon":-9.1303}]}`, bis zu 20 Einträge. Die Koordinaten kommen von `botctl place search`. Zoom und Mitte setzt die Karte selbst. Die Kacheln kommen vom Server (OpenStreetMap), du lädst nichts.
