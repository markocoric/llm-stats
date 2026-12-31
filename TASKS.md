# LLM Stats — Feature Roadmap

Ovaj dokument sadrži predloge za nove funkcionalnosti, rangirane po prioritetu i složenosti.

---

## 🚀 Cost Intelligence Roadmap

### Faza 1: Dublja analitika (Data Depth)

#### 10. ✅ Vremenski intervali (24h/7d/30d/90d)
**Status:** ✅ Završeno (`eba458b`)
- Server-side agregacija u `daily_usage` tabeli
- `GET /api/v1/analytics?range=24h|7d|30d|90d`
- Android + Web dashboard u paritetu

#### 11. 🎯 Token Analitika (Input vs Output)
**Status:** 🔄 U implementaciji
- Parsiranje token podataka iz provider odgovora
- Razdvajanje input/output gde je dostupno (OpenAI, Anthropic)
- Agregacija u `daily_usage` tabeli
- Prikaz u Analytics ekranu (tab "Tokens")
- "Tokens per dollar" metrika

#### 12. 🎯 Rate Limit Traker
**Status:** ⏳ Planned
- Parsiranje `x-ratelimit-*` headera iz API odgovora
- Čuvanje u `snapshots` tabeli (`rate_limit_remaining`, `rate_limit_reset`)
- Prikaz u AccountCard (npr. "RPM: 45/60")
- Alert kad je preostalo < 20%

---

### Faza 2: Inteligencija i Optimizacija (Cost Intelligence)

#### 13. 🎯 Poređenje servisa (Cost per 1M tokens)
**Status:** ⏳ Planned
- `pricing.json` baza sa cenama po modelu
- `GET /api/v1/pricing` endpoint
- Tabela: Provajder | Model | Input/Output cena | Tvoji tokeni | Tvoj trošak
- "Najjeftiniji za tvoj use case" preporuka

#### 14. 🎯 Preporuka plana (PAYG vs Subscription)
**Status:** ⏳ Planned
- Analiza 90-dnevne potrošnje
- Poređenje sa subscription cenama
- Preporuka: "Prebaci se na X, uštedećeš $Y/mesečno"
- Break-even analiza

#### 15. ⏳ Istorija cenovnika
**Status:** ⏳ Planned (nakon #13)
- Snapshot cena sa timestamp-om
- Timeline promena cena
- Notifikacija kad se cena promeni

---

## 🔧 Srednji prioritet (korisno, ali manje kritično)

### 4. Usage breakdown po modelu

**Opis:**
Analitika korišćenja po modelu unutar provajdera.

**Funkcionalnosti:**
- Koji modeli se najviše koriste (GPT-4 vs GPT-3.5, Claude Sonnet vs Opus, itd.)
- Cost per model
- Usage patterns (vreme dana, dan u nedelji)
- Grafikon distribucije usage-a po modelu

**Zašto je korisno:**
Pomaže u optimizaciji — možda koristiš skup model kad ne moraš. Omogućava svesnije biranje modela.

**Složenost:** Visoka (zahteva parsing usage data po modelu, što zavisi od provajdera)

**Status:** ⏳ Planned

---

### 5. Cross-provider analytics

**Opis:**
Ukupna analitika svih provajdera zajedno.

**Funkcionalnosti:**
- Ukupna potrošnja svih provajdera zajedno
- Poređenje provajdera (koji je najjeftiniji za tvoj use case)
- "You spent $127 on LLMs this month" — big picture
- Grafikon ukupne potrošnje kroz vreme

**Zašto je korisno:**
Daje pregled celokupne LLM potrošnje. Korisnici mogu videti gde ide najviše novca.

**Složenost:** Srednja (agregacija postojećih data)

**Status:** ⏳ Planned

---

### 6. Export i reporting

**Opis:**
Mogućnost izvoza usage data za dalje analize.

**Funkcionalnosti:**
- CSV/JSON export usage data
- Monthly PDF report
- Integracija sa spreadsheet-ovima za dalje analize
- Scheduled email reports (opciono)

**Zašto je korisno:**
Korisno za accounting, expense reports, ili ličnu analizu. Omogućava korisnicima da rade custom analize.

**Složenost:** Niska (export je jednostavan, PDF zahteva library)

**Status:** ⏳ Planned

---

## 🎨 Nizak prioritet (nice-to-have)

### 7. Dark mode

**Opis:**
Podrška za tamnu temu.

**Funkcionalnosti:**
- System-preference detection (automatski prati OS setting)
- Manual toggle u Settings-u
- Dark theme za sve ekrane (Status, History, Settings)
- Dark theme za notifikacije i QS tile

**Zašto je korisno:**
Bolje za oči noću, štedi bateriju na OLED ekranima, estetski prijatnije.

**Složenost:** Niska (Compose već podržava dark theme)

**Status:** ⏳ Planned

---

### 8. Interactive widgets

**Opis:**
Napredniji home screen widget sa interakcijom.

**Funkcionalnosti:**
- Tap na widget → otvori specific account
- Swipe za refresh
- More customization (veličina, boje)
- Multiple widget sizes (small, medium, large)

**Zašto je korisno:**
Brži pristup informacijama bez otvaranja app-a.

**Složenost:** Srednja (widget development je specifičan)

**Status:** ⏳ Planned

---

### 9. Multi-language support

**Opis:**
Podrška za više jezika.

**Funkcionalnosti:**
- Serbian (pošto je creator iz Srbije)
- Spanish, German, French, itd.
- System locale detection
- Manual language selection u Settings-u

**Zašto je korisno:**
Šira korisnička baza, bolji UX za non-English korisnike.

**Složenost:** Niska (Android/iOS već imaju i18n podršku)

**Status:** ⏳ Planned

---

### 10. Smart refresh

**Opis:**
Adaptivni refresh interval baziran na usage patterns.

**Funkcionalnosti:**
- Refreshuj češće kad se quota brzo troši
- Refreshuj ređe kad je quota stabilna
- Battery-friendly mode (manje refresh-ova kad je baterija niska)
- User-configurable refresh strategy

**Zašto je korisno:**
Balansira između freshness data i battery life.

**Složenost:** Srednja (zahteva heuristiku za usage patterns)

**Status:** ⏳ Planned

---

## Implementation Order

Preporučeni redosled implementacije:

1. **Smart Alerts** (#1) — najviše korisnosti, već postoji infrastruktura
2. **Usage trends** (#2) — imaš već history data, treba samo analytics layer
3. **Budget tracking** (#3) — korisno za cost management
4. **Export** (#6) — niska složenost, korisno za power users
5. **Dark mode** (#7) — niska složenost, veliki UX improvement
6. **Cross-provider analytics** (#5) — agregacija postojećih data
7. **Usage breakdown** (#4) — visoka složenost, ali korisno
8. **Smart refresh** (#10) — optimizacija
9. **Multi-language** (#9) — niska složenost, ali nije kritično
10. **Interactive widgets** (#8) — specifičan, ali nice-to-have

---

## Notes

- Svi predlozi su diskutabilni — prioriteti se mogu menjati na osnovu user feedback-a
- Neki feature-i mogu biti kombinovani (npr. #1 + #3 = Budget alerts)
- Server-side vs client-side implementacija treba da se proceni za svaki feature
- Neki feature-i zahtevaju server promene, neki su pure client-side
