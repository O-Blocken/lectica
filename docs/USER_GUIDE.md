# User guide

This guide describes Lectica as it works today. Lectica is an unofficial, local-first client for the Studica timetable.

## English

### What the app does

The app shows your Studica timetable on your computer. It can notify you when a lesson is cancelled, moved to another room, or rescheduled. You can pause desktop notifications in Settings or from the system tray. Pausing notifications leaves schedule changes in the Changes view. The app can start when you sign in to your computer, but this is off until you enable it in Settings.

The app currently shows schedule lessons and their subjects, times, rooms, teacher names or initials, and notes. Homework, hand-ins, absence and grades appear once you connect your school Microsoft account (see below); published exams come from the timetable itself. The what-if absence calculator is not available yet. A normal launch needs an internet connection to sign in and sync. The app has no service of its own and sends no telemetry.

### Install and uninstall

**Windows:** No release is published yet, so build the app from a source checkout with Rustup and Cargo (`cargo build --release -p lectica`). To make an installer or a portable zip instead of running from the build folder, run `python packaging/windows/package.py`; it needs NSIS 3 (`makensis`) on `PATH`. The installer is for your Windows account and does not need administrator access. It installs under `%LOCALAPPDATA%\Programs\Lectica` and adds a Start menu shortcut. A desktop shortcut is optional and unchecked by default. The installer does not turn on autostart. To remove the app, use its uninstaller from the Start menu or Windows Settings → Apps. Uninstalling keeps the app’s local data. To delete that data too, follow “Delete all local data” below.

**Linux:** Use a supported desktop session, such as Wayland or X11, install the runtime libraries listed in [the contributing guide](../.github/CONTRIBUTING.md#ubuntu-2404-lts), then build and run from a source checkout with Rustup and Cargo:

```sh
cargo run -p lectica
```

To uninstall a source-built copy, stop the app and remove the checkout or the binary you built. Remove its local data separately if you want a clean uninstall. Tray icons, notifications, autostart, and secure credential storage depend on services provided by your Linux desktop. Credential storage needs a Secret Service provider. On Ubuntu, the contributing guide lists runtime packages for a minimal installation.

### First sign-in with MitID

Open the app and enter your MitID username. Follow the prompt in the MitID app. Depending on the challenge, either open MitID and approve the request, or choose “Scan QR code” and scan the QR code shown on screen. The QR code alternates between two frames. Keep both frames visible while MitID reads them. If prompted for a one-time code, enter the displayed code in MitID. Complete the approval in MitID. If your account can access multiple schools, choose the school whose timetable you want to sync.

If the login shows a STIL security check, the request was challenged by `security-check.stil.dk`. Disable your VPN or proxy and retry the sign-in. Do not try to bypass the security check. If it persists, retry later or contact your school’s IT support.

### Getting around

The app opens on the **Dashboard**: the lesson running now and the next one, the rest of today, your upcoming deadlines, the newest important schedule changes, upcoming tests and exams, and whether the last sync worked. Each card has a link to its full view, and pressing a lesson or a deadline opens it. The views are numbered in the order of the sidebar, and the number keys open them: `1` Dashboard, `2` Schedule, `3` Assignments, `4` Homework, `5` Changes, `6` Absence, `7` Grades. **Settings** sits under the views. At the foot of the sidebar you see when the app last synced (with a button to sync now) and **Log out**, which asks before it signs you out.

On a phone, the tab bar at the bottom holds Dashboard, Schedule, Assignments and Homework. **More** opens a sheet with Changes, Absence, Grades and Settings; a dot on More means there are unread changes. Back closes the sheet, and from any other view it takes you to the Dashboard.

### Assignments and homework (school Microsoft account)

Homework and hand-ins live in Studica's Microsoft Teams app, not in the timetable, so they need a second sign-in with your school Microsoft account. Open **Assignments** (key `3`) and choose **Connect school Microsoft account**. The app shows a short code and a button that opens `https://login.microsoft.com/device`. Enter the code on that page, sign in with the account you use for Teams at school, and approve the sign-in. The code works for a few minutes; the app counts down the time left. The app never asks for your Microsoft password.

**Assignments** lists your hand-ins and **Homework** (key `4`) your homework, each grouped as Overdue, Due today, This week, Upcoming and Done and sorted by due date. Homework for a lesson that has already happened goes under Earlier instead of Overdue, newest first, so old reading you never ticked off doesn't pile up as overdue. Each row shows the class, the title, when it is due, its status (not handed in, handed in, handed in late, graded with the grade, or homework to do and done) and a paperclip when a hand-in has attachments. **Hide done** leaves finished work out of both lists. Homework tied to a lesson opens that lesson, and lessons with homework show it in their details.

The Microsoft sign-in is stored separately in the operating system credential store and refreshes silently. When it expires, Assignments offers **Reconnect**. **Settings** shows the connection under **School Microsoft account**; **Disconnect** removes that sign-in and the cached assignments, homework, absence and grades and leaves your timetable alone. If your school's Microsoft policy blocks this kind of sign-in, the app says so and the timetable keeps working.

### Absence, grades and exams

Absence and grades have a view each: **Absence** (key `6`) and **Grades** (key `7`). **Upcoming tests and exams** come first in the Grades view and also show on the Dashboard. They come from your timetable, so they show without the Microsoft sign-in: each published exam lists its subject, whether it is an exam or an internal test, oral or written, every date and time with what happens then, the exam room and the preparation room, and how far off it is. Exams that are over disappear, and the day an exam is held carries a small exam mark in the schedule's day heading.

Absence and grades live in the same Microsoft Teams app as assignments, so they need the same school Microsoft sign-in (the page offers **Connect school Microsoft account**, or **Reconnect** when it expired, and shows the earlier figures with a note while it is expired). Once synced, the **Absence** view shows your total absence as a large percentage, with how many full and partial absence registrations it rests on, and a bar with a line at 10%. The 10% line is only a guide so you can keep an eye on your absence; your school's own rules may differ, and the app does not say what any school does about it. Below that, every subject is listed with its percentage, hours and registrations, highest absence first; subjects above 10% carry an **Above 10%** mark, and a figure Studica did not give shows as a dash. The percentages are read as 0 to 100 as Studica names them; if a figure ever looks wrong, trust Studica's own page and please report it.

Under the total, a chart draws every subject as a bar against the 10% line, so the subjects near or over it stand out; the table below still gives the exact figures. In **Grades**, a subject with at least two dated grades on the 7-step scale gets a trend line across its card and a sentence such as "Up from 7 to 10".

**What if I miss lessons?** Below the absence figures, tick the coming lessons you might miss. The app shows an *estimate* of your total and per-subject absence next to the current figures and updates it as you tick; it also shows the estimate if you attend everything. Studica does not publish how it counts absence, so the app assumes the percentage is the time you were absent out of the lesson time so far, works out that lesson time from your reported hours and percentage, counts a missed lesson in full and treats every coming lesson shown as held. It cannot estimate a subject with no registered absence yet. Your ticks stay on the screen only: nothing is saved or sent, and they are cleared when you leave the page.

**What if I get…?** Below your grades, pick a subject and a grade on the 7-step scale and press *Add grade* to see what your average would become, overall and per subject, and how far it moves from your current average. Add several; *Remove* takes one out again. It starts from the same weighted grades as the average card above, and an added grade counts with its subject's weight (an added 12 in an A-level subject moves the average more than one in a C-level subject). Under *What do I need?* set a target average and how many more grades you expect: the app tells you the lowest grade you must average (counting each like a C-level grade), rounded up to the next step, or that it is not possible, or that any grade will do. All of it is an *estimate* that follows your recorded grades, not your school's own rules. Your added grades stay on the screen only: nothing is saved or sent, and they are cleared when you leave the page.

**Grades** lists each subject with its latest grade large, with the kind (term, annual or exam grade, or the code Studica uses when the kind is not recognised), the date and the teacher's comment, followed by the earlier grades of that subject, newest first. Grades are shown on the Danish 7-step scale (12, 10, 7, 4, 02, 00, -3); an entry without a grade shows a dash. When at least two subjects have a grade on that scale, an estimated exam average is shown. It is weighted the way the exam result is: A-level subjects count 2, B-level 1.5 and C-level 1 (the large written project, SRP or SOP, counts 2), using each subject's newest term or annual grade plus any exam grades, with a subject's weight split equally between them. A subject whose level is unknown counts as C, and the bonus for extra A-level subjects is not included, so it is an estimate, not your official result.

### Where information is stored

The refresh token, and its optional expiry time, are stored in the operating system’s credential store. Access tokens stay in memory while the app runs. Your timetable, detected schedule changes, and cached teacher, room, and lesson-time lookups are stored in a local SQLite database in the OS data folder. Teacher names or initials in that cache relate to lessons on your own timetable. Lesson snapshots are retained from 28 days in the past through 56 days ahead. Schedule-change history is retained for 90 days or the newest 500 entries, whichever keeps more. Unseen high-priority changes inside the retention window are kept. Teacher, room, and lesson-time lookups are refreshed after 7 days and removed after 90 days without refresh. Settings, including your selected school and student entity and your preferences, are in `settings.toml` in the OS configuration folder. No refresh token is written to the settings file or schedule database. The Microsoft sign-in keeps its own refresh token as a separate credential-store entry, and the assignments, homework, absence and grades it fetches are cached in the same local database and replaced on every sync.

Default folders are `%LOCALAPPDATA%\lectica\data\` for the schedule database and `%APPDATA%\lectica\settings.toml` for settings on Windows, and `~/.local/share/lectica/` and `~/.config/lectica/settings.toml` on Linux. Exact platform paths follow the OS data-directory conventions. The app sends no telemetry and operates without an app-owned server.

### Sign out and delete local data

Choose **Log out** at the foot of the sidebar and confirm, or **Sign out** in Settings. This removes the stored refresh token, clears the selected school and student identifiers and the cached timetable and schedule-change history, removes the Microsoft sign-in and the cached assignments, homework, absence and grades, and stops schedule polling. Your preferences stay in `settings.toml`.

To delete all app data, first sign out and quit the app. Remove its data folder and configuration folder listed above. The refresh token is held separately by the OS credential service, so also remove the app’s `lectica` credential there if sign-out could not clear it. On Linux, removing a source checkout or binary does not remove these user files.

### Notifications and autostart

Turn **Pause notifications** on in Settings, or choose **Pause Notifications** from the tray menu. Changes continue to be recorded in the Changes view. Turn the setting off to resume desktop alerts. Three more notifications have their own switches in Settings, all on by default except showing the grade: **Deadline reminders** (the evening before and a few hours before a hand-in or homework that is still open, in one notification when several are due), **New grades** (with **Show the grade in the notification** off by default, so a locked screen does not show it) and **Weekly preview** (Sunday evening: changes, cancelled lessons, deadlines and exams in the coming week). Grades and deadlines need the school Microsoft account; existing grades never trigger a notification when you first sign in. On Android these arrive when the background sync runs, up to about half an hour late. Enable **Start Lectica when I log in** in Settings if you want the app to start with your computer. Autostart is off by default. If the window flickers, stays blank or crashes on your graphics card, turn on **Use software rendering** under Graphics in Settings on the computer: Lectica then draws on the processor from its next start.

### Export to a calendar app

On the desktop, **Settings → Calendar → Save .ics file** writes your schedule to a file that Apple Calendar, Google Calendar, Proton Calendar, Thunderbird and most other calendar apps can import. The file covers this week and the next seven, as far as the app has them in its local cache (it keeps lessons up to 56 days ahead), and holds lessons, exams and school events. Cancelled lessons are included and marked as cancelled. Times use Danish time and follow daylight saving. Each event has a stable id, so importing a newer export into the same calendar updates the events instead of adding them twice. The file contains subject, room, teacher initials and notes, and no name or other personal identifier. The app shows whether the file was saved and how many events it holds. The Android app has no export yet.

Choose **Save deadlines** for a separate file of unfinished assignments and homework due in the same eight weeks. It includes overdue work from this week. Items without a due date are skipped. The events appear at their due time and leave your calendar free. The file contains class names, titles and homework text, so choose a private calendar. This is a snapshot. Completing an item later does not remove a previously imported event.

### Appearance

Under **Appearance** in Settings, choose **System** to follow your device's light or dark setting (it changes as the device does), or fix the app to **Dark** or **Light**. The change applies immediately and is remembered.

### Android home-screen widget

On Android, long-press the home screen, choose Widgets and add **Lectica**. It shows the lesson in progress or the next one with its room and times, and below it the rest of today (drag its corner taller to see more lessons). Cancelled lessons are struck through and marked in red, room changes and moved lessons in amber or blue, new lessons in green, and a small badge counts today's changes. It follows your phone's light or dark theme and the app's language. It updates after every sync and when a lesson starts or ends (Android may delay that by a few minutes). If you are signed out or your session has expired it asks you to open the app; tapping the widget opens Lectica.

### Command palette (Ctrl+K)

Press **Ctrl+K** (**Cmd+K** on a Mac) anywhere in the app to search. Start typing and the list narrows: views (Dashboard, Schedule, Assignments, Homework, Changes, Absence, Grades, Settings), lessons from your cached schedule (find one by subject, room or teacher code), assignments and homework, the subjects of your grades and exams, and actions such as **Sync now**, **Go to today**, switching between the Week and Day views, opening the calendar or switching language. Capitals and accents do not matter: `idraet` finds Idræt and `ovelse` finds Øvelse. Use the arrow keys to choose, **Enter** to open or run the highlighted result, and **Escape** to close. A lesson opens on its day with its details. Clicking or tapping a result works too. On a phone, the search button in the top bar opens the same search.

### Language

The interface is available in English, Danish, Arabic, Ukrainian, Turkish, Polish, Somali, Urdu and Persian. Under **Language** in Settings, choose **System** to follow your device language, or pick a language (each is listed in its own name) to fix it. Arabic, Urdu and Persian lay the app out right to left. The change applies immediately. The MitID sign-in screens are English only for now.

### Troubleshooting

- **MitID sign-in fails:** Check the username and try again. Approve the request in MitID before it expires. For a STIL security check, disable VPN or proxy and retry. Never bypass that check.
- **No timetable or updates:** Check your internet connection, use **Sync Now**, and confirm the correct school is selected. If your session has expired, sign in again.
- **Linux tray, notifications, or credentials fail:** Check that your desktop provides a StatusNotifierItem tray host, a notification service, and a Secret Service credential provider. Check the runtime libraries in the contributing guide.
- **Assignments, absence or grades stay empty, or the Microsoft sign-in fails:** Connect your school Microsoft account under **Assignments**, **Homework**, **Absence** or **Grades**. If the code expires, get a new one. If your school blocks the sign-in, ask your school's IT support whether device sign-in can be allowed. If the app says Studica changed its Teams app, look for a newer version of the app.
- **Autostart does not take effect:** Confirm it is enabled in Settings. Linux desktop support varies.
- **Still stuck:** Retry later and contact your school’s IT support for account or timetable access issues.

## Dansk

### Hvad appen kan

Appen viser dit skema fra Studica på computeren. Den kan give dig en notifikation, når et modul bliver aflyst, rykket eller flyttet til et andet lokale. Du kan sætte notifikationer på pause i Indstillinger eller i menuen ved appens ikon. Ændringerne står stadig under Ændringer. Appen kan starte, når du logger på computeren, men autostart er slået fra, indtil du selv aktiverer det.

Appen viser skemamoduler med fag, tid, lokale, lærerens navn eller initialer og eventuelle noter. Lektier, afleveringer, fravær og karakterer vises, når du har forbundet skolens Microsoft-konto (se nedenfor); offentliggjorte eksamener kommer fra selve skemaet. Du skal have internet for at logge ind og hente nye skemaoplysninger. Appen sender ingen telemetri og bruger ingen af sine egne servere.

### Installation og afinstallation

**Windows:** Der findes endnu ingen udgivelse, så byg appen fra en kildekode-checkout med Rustup og Cargo (`cargo build --release -p lectica`). Vil du have et installationsprogram eller en portabel zip i stedet for at køre den byggede app, så kør `python packaging/windows/package.py`; den kræver NSIS 3 (`makensis`) i `PATH`. Installationsprogrammet gælder kun for din Windows-bruger og kræver ikke administratorrettigheder. Appen installeres i `%LOCALAPPDATA%\Programs\Lectica` og får en genvej i Start-menuen. En genvej på skrivebordet er valgfri og er ikke valgt som standard. Installationsprogrammet slår ikke autostart til. Afinstallér via appens afinstalleringsprogram i Start-menuen eller under Indstillinger → Apps i Windows. Dine appdata bliver liggende. Se “Slet alle lokale data” nedenfor, hvis de også skal slettes.

**Linux:** Appen kræver et understøttet skrivebordsmiljø, for eksempel Wayland eller X11. Installér de nødvendige runtime-biblioteker fra [bidragyderguiden](../.github/CONTRIBUTING.md#ubuntu-2404-lts), og byg og start appen fra en kildekode-checkout med Rustup og Cargo:

```sh
cargo run -p lectica
```

Hvis du selv har bygget appen, så luk den og slet checkout-mappen eller den kompilerede fil for at fjerne programmet. Slet appens lokale data separat, hvis du vil af med det hele. Proceslinjeikon, notifikationer, autostart og sikker lagring af login afhænger af Linux-skrivebordets tjenester. Sikker lagring kræver en Secret Service-udbyder. Bidragyderguiden nævner de nødvendige runtime-pakker til en minimal Ubuntu-installation.

### Første login med MitID

Åbn appen, og skriv dit MitID-brugernavn. Følg beskeden i MitID-appen. Afhængigt af loginmetoden skal du enten åbne MitID og godkende anmodningen eller vælge “Scan QR-kode” og scanne QR-koden på skærmen. QR-koden skifter mellem to billeder. Hold begge billeder synlige, mens MitID læser dem. Hvis du bliver bedt om en engangskode, skal du skrive den viste kode i MitID. Godkend login i MitID. Hvis din konto har adgang til flere skoler, skal du vælge den skole, hvis skema appen skal hente.

Hvis login viser et STIL-sikkerhedstjek, er anmodningen blevet stoppet af `security-check.stil.dk`. Slå VPN eller proxy fra, og prøv igen. Forsøg ikke at omgå sikkerhedstjekket. Hvis det stadig sker, så prøv igen senere eller kontakt skolens IT-support.

### Sådan finder du rundt

Appen åbner på **Overblik**: den igangværende og den næste lektion, resten af dagen, dine kommende frister, de nyeste vigtige skemaændringer, kommende prøver og eksamener, og om den seneste synkronisering lykkedes. Hvert kort har et link til den fulde visning, og et tryk på en lektion eller en frist åbner den. Visningerne er nummereret i sidepanelets rækkefølge, og taltasterne åbner dem: `1` Overblik, `2` Skema, `3` Opgaver, `4` Lektier, `5` Ændringer, `6` Fravær, `7` Karakterer. **Indstillinger** ligger under visningerne. Nederst i sidepanelet ser du, hvornår appen sidst synkroniserede (med en knap til at synkronisere nu), og **Log ud**, som spørger, før du bliver logget ud.

På en telefon har fanebjælken forneden Overblik, Skema, Opgaver og Lektier. **Mere** åbner et ark med Ændringer, Fravær, Karakterer og Indstillinger; en prik på Mere betyder, at der er ulæste ændringer. Tilbage lukker arket, og fra enhver anden visning fører den dig til Overblik.

### Afleveringer og lektier (skolens Microsoft-konto)

Lektier og afleveringer ligger i Studicas Microsoft Teams-app og ikke i skemaet, så de kræver et ekstra login med skolens Microsoft-konto. Åbn **Opgaver** (tast `3`), og vælg **Forbind skolens Microsoft-konto**. Appen viser en kort kode og en knap, der åbner `https://login.microsoft.com/device`. Skriv koden på den side, log ind med den konto, du bruger til Teams på skolen, og godkend loginnet. Koden virker i nogle få minutter, og appen tæller tiden ned. Appen spørger aldrig om din Microsoft-adgangskode.

**Opgaver** viser dine afleveringer og **Lektier** (tast `4`) dine lektier, hver delt i Overskredet, I dag, I denne uge, Kommende og Færdige og sorteret efter frist. Hver række viser fag, titel, frist, status (ikke afleveret, afleveret, afleveret for sent, bedømt med karakter, eller lektie der skal laves og lavet) og en papirclips, når en aflevering har bilag. **Skjul færdige** udelader det, du er færdig med, i begge lister. En lektie, der hører til en lektion, åbner lektionen, og lektioner med lektier viser dem i detaljerne.

Microsoft-loginnet gemmes særskilt i operativsystemets adgangskodelager og fornyes i baggrunden. Når det udløber, tilbyder Opgaver **Forbind igen**. I **Indstillinger** står forbindelsen under **Skolens Microsoft-konto**; **Afbryd** fjerner loginnet og de gemte afleveringer, lektier, fravær og karakterer og rører ikke ved dit skema. Hvis skolens Microsoft-regler blokerer den slags login, siger appen det, og skemaet virker stadig.

### Fravær, karakterer og eksamener

Fravær og karakterer har hver sin visning: **Fravær** (tast `6`) og **Karakterer** (tast `7`). **Kommende prøver og eksamener** står øverst i Karakterer og også på Overblik. De kommer fra dit skema og vises derfor uden Microsoft-login: hver offentliggjort eksamen viser fag, om det er en eksamen eller en intern prøve, mundtlig eller skriftlig, alle datoer og tidspunkter med hvad der sker, eksamenslokale og forberedelseslokale og hvor langt der er til. Eksamener, der er overstået, forsvinder, og den dag, en eksamen holdes, har en lille eksamensmarkering i skemaets dagsoverskrift.

Fravær og karakterer ligger i samme Microsoft Teams-app som afleveringerne og kræver derfor samme login med skolens Microsoft-konto (siden tilbyder **Forbind skolens Microsoft-konto** eller **Forbind igen**, når loginnet er udløbet, og viser de tidligere tal med en besked, mens det er udløbet). Når tallene er hentet, viser visningen **Fravær** dit samlede fravær som en stor procent, med antal hele og delvise fraværsregistreringer bag, og en bjælke med en streg ved 10 %. Stregen ved 10 % er kun en rettesnor, så du kan holde øje med dit fravær. Din skoles egne regler kan afvige, og appen siger ikke, hvad en skole gør ved fravær. Under det står hvert fag med procent, timer og registreringer, højeste fravær først. Fag over 10 % har en markering **Over 10 %**, og et tal, Studica ikke har givet, vises som en tankestreg. Procenterne læses som 0 til 100, sådan som Studica navngiver dem. Ser et tal forkert ud, så stol på Studicas egen side, og giv gerne besked.

Under totalen tegner et diagram hvert fag som en bjælke mod 10 %-stregen, så fag tæt på eller over den er nemme at få øje på. Tabellen nedenunder viser stadig de præcise tal. I **Karakterer** får et fag med mindst to daterede karakterer på 7-trinsskalaen en udviklingslinje i hele kortets bredde og en sætning som "Op fra 7 til 10".

**Hvad hvis jeg misser timer?** Under fraværstallene kan du sætte kryds ved de kommende timer, du måske misser. Appen viser et *skøn* over dit samlede og dit fag-fravær ved siden af de nuværende tal og opdaterer det, mens du sætter kryds. Den viser også skønnet, hvis du møder op til det hele. Studica oplyser ikke, hvordan fravær tælles, så appen antager, at procenten er den tid, du har været væk, af undervisningstiden indtil nu, regner undervisningstiden ud fra dine registrerede timer og din procent, tæller en misset time fuldt ud og regner alle viste kommende timer som afholdt. Den kan ikke skønne et fag, hvor der endnu ikke er registreret fravær. Dine kryds bliver kun på skærmen: intet gemmes eller sendes, og de nulstilles, når du forlader siden.

**Hvad hvis jeg får…?** Under dine karakterer vælger du et fag og en karakter på 7-trinsskalaen og trykker *Tilføj karakter* for at se, hvad dit gennemsnit ville blive, samlet og pr. fag, og hvor meget det flytter sig fra dit nuværende gennemsnit. Tilføj flere; *Fjern* tager en af dem væk igen. Studica sender ingen vægte (fx ECTS eller eksamen kontra årskarakter), så beregneren tæller hver karakter, du har på 7-trinsskalaen, én gang og siger det på skærmen; gennemsnitskortet ovenfor er et andet tal (den seneste karakter i hvert fag). Under *Hvad skal jeg bruge?* sætter du et målgennemsnit og hvor mange karakterer mere, du venter: appen viser det laveste gennemsnit, du skal opnå, rundet op til næste trin, eller at det ikke kan lade sig gøre, eller at alle karakterer er nok. Alt er et *skøn* ud fra dine registrerede karakterer, ikke skolens egne regler. Dine tilføjede karakterer bliver kun på skærmen: intet gemmes eller sendes, og de nulstilles, når du forlader siden.

**Karakterer** viser hvert fag med seneste karakter stor sammen med typen (standpunkts-, års- eller eksamenskarakter, eller den kode Studica bruger, når typen ikke genkendes), datoen og lærerens kommentar, og derunder fagets tidligere karakterer med de nyeste først. Karaktererne vises på 7-trinsskalaen (12, 10, 7, 4, 02, 00, -3), og en post uden karakter viser en tankestreg. Når mindst to fag har en karakter på skalaen, vises et simpelt gennemsnit af den seneste karakter i hvert fag, markeret som ikke vægtet og ikke et officielt gennemsnit.

### Hvor gemmes oplysningerne?

Refresh-tokenet og dets eventuelle udløbstid gemmes i operativsystemets adgangskodelager. Access tokens findes kun i hukommelsen, mens appen kører. Dit skema, registrerede skemaændringer og opslag over lærere, lokaler og lektionslængder gemmes i en lokal SQLite-database i operativsystemets datamappe. Lærernavne og initialer i cachen knytter sig til dit eget skema. Skemamoduler gemmes fra 28 dage tilbage til 56 dage frem. Ændringshistorikken gemmes i 90 dage eller som de nyeste 500 ændringer, alt efter hvad der gemmer flest. Ulæste ændringer med høj prioritet gemmes inden for perioden. Lærer-, lokale- og lektionsoplysninger hentes igen efter 7 dage og slettes efter 90 dage uden opdatering. Indstillinger, blandt andet valgt skole, elev-id og dine valg, ligger i `settings.toml` i operativsystemets konfigurationsmappe. Refresh-tokenet ligger hverken i indstillingsfilen eller skemadatabasen. Microsoft-loginnet har sit eget refresh-token som en separat post i adgangskodelageret, og de afleveringer og lektier, det henter, gemmes i samme lokale database og erstattes ved hver synkronisering.

Standardmapperne er `%LOCALAPPDATA%\lectica\data\` til skemadatabasen og `%APPDATA%\lectica\settings.toml` til indstillinger på Windows. På Linux er det `~/.local/share/lectica/` til data og `~/.config/lectica/settings.toml` til indstillinger. De præcise mapper følger operativsystemets standarder. Appen sender ingen telemetri og bruger ingen server, som projektet selv driver.

### Log ud og slet lokale data

Vælg **Log ud** nederst i sidepanelet og bekræft, eller **Log ud** i Indstillinger. Det fjerner det gemte refresh-token, sletter de valgte skole- og elev-id'er og den gemte skemacache med ændringshistorik, fjerner Microsoft-loginnet og de gemte afleveringer og lektier og stopper skemasynkroniseringen. Dine indstillinger bliver liggende i `settings.toml`.

Hvis alle appdata skal slettes, så log først ud og luk appen. Slet derefter datamappen og indstillingsmappen nævnt ovenfor. Refresh-tokenet opbevares særskilt af operativsystemets adgangskodetjeneste. Hvis logout ikke kunne fjerne det, skal du også slette appens `lectica`-login dér. På Linux sletter det ikke dine brugerdata, hvis du kun fjerner kildekoden eller programfilen.

### Notifikationer og autostart

Slå **Sæt notifikationer på pause** til i Indstillinger, eller vælg **Sæt notifikationer på pause** i menuen ved proceslinjeikonet. Skemaændringer står fortsat under Ændringer. Slå indstillingen fra igen for at få notifikationer. Tre flere notifikationer har hver deres kontakt i Indstillinger og er slået til som standard, bortset fra visning af selve karakteren: **Påmindelser om frister** (aftenen før og et par timer før en aflevering eller lektie, der stadig er åben, samlet i én notifikation), **Nye karakterer** (med **Vis karakteren i notifikationen** slået fra som standard, så en låst skærm ikke viser den) og **Ugens overblik** (søndag aften: ændringer, aflyste lektioner, frister og eksamener i den kommende uge). Karakterer og frister kræver skolens Microsoft-konto; eksisterende karakterer giver aldrig en notifikation, når du logger ind første gang. På Android kommer de, når baggrundssynkroniseringen kører, op til ca. en halv time senere. Aktivér **Start Lectica, når jeg logger ind** i Indstillinger, hvis appen skal åbne sammen med computeren. Autostart er slået fra som standard. Hvis vinduet flimrer, er tomt eller lukker ned på dit grafikkort, kan du slå **Brug softwarerendering** til under Grafik i Indstillinger på computeren: Lectica tegner så med processoren fra næste start.

### Widget på Android-hjemmeskærmen

På Android: tryk længe på hjemmeskærmen, vælg Widgets og tilføj **Lectica**. Den viser den igangværende eller næste lektion med lokale og tider og under den resten af dagen (træk i hjørnet for at se flere lektioner). Aflyste lektioner er streget over og markeret med rødt, lokaleskift og flyttede lektioner med gult eller blåt, nye lektioner med grønt, og et lille mærke tæller dagens ændringer. Den følger telefonens lyse eller mørke tema og appens sprog. Den opdateres efter hver synkronisering og når en lektion begynder eller slutter (Android kan forsinke det et par minutter). Er du logget ud, eller er sessionen udløbet, beder den dig åbne appen; tryk på widgetten for at åbne Lectica.

### Kommandopalet (Ctrl+K)

Tryk på **Ctrl+K** (**Cmd+K** på en Mac) hvor som helst i appen for at søge. Skriv, så smalles listen ind: visninger, lektioner fra dit gemte skema (find dem på fag, lokale eller lærerkode), afleveringer og lektier, fagene bag dine karakterer og eksamener samt handlinger som **Synkroniser nu**, **Gå til i dag**, skift mellem uge- og dagsvisning, åbn kalenderen eller skift sprog. Store bogstaver og accenter er ligegyldige: `idraet` finder Idræt og `ovelse` finder Øvelse. Brug piletasterne til at vælge, **Enter** til at åbne eller udføre det markerede resultat og **Escape** til at lukke. En lektion åbner på sin dag med detaljerne. Det virker også at klikke eller trykke på et resultat. På en telefon åbner søgeknappen i topbaren den samme søgning.

### Sprog

Grænsefladen findes på dansk, engelsk, arabisk, ukrainsk, tyrkisk, polsk, somali, urdu og persisk. Vælg **System** under **Sprog** i Indstillinger for at følge computerens sprog, eller vælg et sprog (hvert står på sit eget sprog) for at fastlåse det. Arabisk, urdu og persisk vises fra højre mod venstre. Ændringen slår igennem med det samme. Login-skærmene til MitID er indtil videre kun på engelsk.

### Eksport til kalenderapp

På computeren gemmer **Indstillinger → Kalender → Gem .ics-fil** dit skema i en fil, som Apple Kalender, Google Kalender, Proton Calendar, Thunderbird og de fleste andre kalenderapps kan importere. Filen dækker denne uge og de næste syv, så langt appen har dem i sin lokale cache (lektioner gemmes op til 56 dage frem), og indeholder lektioner, prøver og skolebegivenheder. Aflyste lektioner er med og markeret som aflyst. Tiderne er dansk tid og følger sommertid. Hver begivenhed har et fast id, så en nyere eksport, der importeres i samme kalender, opdaterer begivenhederne i stedet for at tilføje dem to gange. Filen indeholder fag, lokale, læreres initialer og noter, men intet navn eller andet personligt id. Appen viser, om filen blev gemt, og hvor mange begivenheder den indeholder. Android-appen har endnu ikke eksport.

Vælg **Gem frister** for at gemme ufærdige afleveringer og lektier med frist i de samme otte uger i en separat fil. Overskredne frister fra denne uge er med. Poster uden frist springes over. Begivenhederne vises på fristtidspunktet og blokerer ikke din kalender. Filen indeholder holdnavne, titler og lektietekst, så vælg en privat kalender. Når du senere afslutter en opgave, fjernes en allerede importeret begivenhed ikke automatisk.

### Fejlfinding

- **MitID-login virker ikke:** Kontrollér brugernavnet, og prøv igen. Godkend anmodningen i MitID, inden den udløber. Ved et STIL-sikkerhedstjek skal du slå VPN eller proxy fra og prøve igen. Omgå ikke sikkerhedstjekket.
- **Skemaet eller opdateringer mangler:** Kontrollér internetforbindelsen, vælg **Synkroniser nu**, og tjek, at den rigtige skole er valgt. Hvis sessionen er udløbet, skal du logge ind igen.
- **Proceslinjeikon, notifikationer eller adgangskodelager driller på Linux:** Kontrollér, at skrivebordsmiljøet har en tray-host, en notifikationstjeneste og en Secret Service-udbyder. Se runtime-bibliotekerne i bidragyderguiden.
- **Opgaver, fravær eller karakterer er tomme, eller Microsoft-login virker ikke:** Forbind skolens Microsoft-konto under **Opgaver**, **Lektier**, **Fravær** eller **Karakterer**. Hvis koden udløber, så hent en ny. Hvis skolen blokerer loginnet, så spørg skolens IT-support, om enhedslogin kan tillades. Hvis appen skriver, at Studica har ændret sin Teams-app, så find en nyere version af appen.
- **Autostart virker ikke:** Kontrollér, at det er slået til i Indstillinger. Linux-understøttelse afhænger af skrivebordsmiljøet.
- **Stadig problemer:** Prøv igen senere, og kontakt skolens IT-support, hvis det handler om konto eller adgang til skemaet.

## Privacy / Privatliv

### English

The app connects directly from your device to Studica and, during sign-in, to KMD identity services, Unilogin, NemLog-in, and MitID. Login and schedule requests use those providers to authenticate you and retrieve your own school timetable. The project does not operate an intermediary server, and the app sends no telemetry. Requests to the named identity and school services occur only as part of sign-in and Studica access. If you connect your school Microsoft account (assignments, homework, absence and grades), the app also talks to Microsoft's sign-in service and to Studica's Microsoft Teams service, again directly from your device.

If you turn on **AI assistants** in Settings and connect an AI app, that app can read the cached schedule, changes, exams, assignments and homework, and absence and grades if you turn those on too. Most AI apps send what they read to the company behind them, under that company's terms. Access is off by default, and turning it off does not delete what an app has already received. See [`MCP.md`](MCP.md).

The app stores a refresh token in the operating system credential store (a second one if you connect your school Microsoft account), a local schedule and change-history cache, cached assignments, homework, absence figures and grades, teacher names or initials and room/lesson-time lookups needed to show your own timetable, and preferences plus selected school/student identifiers in a settings file. Access tokens stay in memory. Cache retention follows the limits described above. Signing out clears the refresh token, the selected identity and the cached schedule; deleting all local data also requires removing the OS credential and the data and configuration folders.

You can review, correct, or delete local app data yourself using the steps in this guide. Access to or correction of information held by Studica, your school, or identity providers is handled by those organisations under their own processes. The app does not provide a separate account or server-side profile.

This is an unofficial independent project. It is not affiliated with or endorsed by KMD, Studica, STIL, the Danish Agency for Digital Government (Digitaliseringsstyrelsen), or MitID.

### Dansk

Appen forbinder direkte fra din enhed til Studica og, under login, til KMD's identitetstjenester, Unilogin, NemLog-in og MitID. Tjenesterne bruges til at bekræfte dit login og hente skemaet fra din skole. Projektet driver ingen mellemserver, og appen sender ingen telemetri. Forbindelser til de nævnte login- og skematjenester sker kun i forbindelse med login og adgang til Studica. Hvis du forbinder skolens Microsoft-konto (afleveringer, lektier, fravær og karakterer), taler appen også direkte fra din enhed med Microsofts loginsystem og med Studicas Microsoft Teams-tjeneste.

Hvis du slår **AI-assistenter** til i Indstillinger og forbinder en AI-app, kan den læse det gemte skema, ændringer, prøver, afleveringer og lektier, og også fravær og karakterer, hvis du slår dem til. De fleste AI-apps sender det, de læser, til firmaet bag på firmaets egne vilkår. Adgangen er slået fra som standard, og når du slår den fra igen, slettes det ikke, som en app allerede har fået. Se [`MCP.md`](MCP.md) (på engelsk).

Appen gemmer et refresh-token i operativsystemets adgangskodelager (et ekstra, hvis du forbinder skolens Microsoft-konto), en lokal cache med skema, ændringshistorik, afleveringer, lektier, fravær og karakterer, lærernavne eller initialer samt lokale- og lektionsoplysninger, der skal bruges til at vise dit eget skema, og dine valg samt valgte skole- og elev-id i en indstillingsfil. Access tokens findes kun i hukommelsen. Cachen slettes efter tidsgrænserne beskrevet ovenfor. Når du logger ud, fjernes refresh-tokenet, det valgte skole- og elev-id og den gemte skemacache. Hvis alle lokale data skal væk, skal du også slette adgangskoden fra operativsystemets lager og fjerne data- og indstillingsmapperne.

Du kan selv se, rette eller slette appens lokale data ved at følge denne guides trin. Hvis du vil se eller rette oplysninger, som Studica, skolen eller loginudbyderne har, skal du kontakte organisationerne efter deres egne procedurer. Appen har ingen separat konto eller serverprofil.

Projektet er uofficielt og uafhængigt. Det er ikke tilknyttet eller godkendt af KMD, Studica, STIL, Digitaliseringsstyrelsen eller MitID.
