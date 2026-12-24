# Hälytys ensin: potilasmonitorin käyttöliittymä pienelle näytölle

Demon käyttöliittymän saa rakentaa lähes kokonaan Rustilla, mutta kolme asiaa on ratkaistava ennen ulkoasua: **hälytyslogiikka omaan prosessiinsa, jokaiselle arvolle näkyvä kelpoisuus ja ikä, ja tekoälylle pelkkä lukuoikeus potilastietoon**. Nämä kolme seuraavat suoraan standardeista ja säädöksistä: monitorin on osoitettava mitatun arvon kelpoisuus tai annettava tekninen hälytys ([IEC 80601-2-49 A1:2024](https://cdn.standards.iteh.ai/samples/82716/cb76e45aa3004199b7cb7c54eedefe83/IEC-80601-2-49-2018-Amd-1-2024.pdf)), hälytyksen kuittaus ei saa poistaa näkyvää merkkiä ([IEC 60601-1-8 A1:2012](https://cdn.standards.iteh.ai/samples/17876/c0a962852eac41409d13c0fe44a23cea/IEC-60601-1-8-2006-AMD1-2012.pdf)), ja tekoälyn rajoitusten on oltava sellaisia, joita se ei voi itse ohittaa ([MDCG 2025-6](https://health.ec.europa.eu/latest-updates/mdcg-2025-6-faq-interplay-between-medical-devices-regulation-vitro-diagnostic-medical-devices-2025-06-19_en)). 3,7 tuuman näytöllä tila on tiukin rajoite: kun yksi luku mitoitetaan luettavaksi kolmen metrin päästä ja painikkeet hansikaskäteen, päänäkymään jää yksi käyrä. Suositus on Slint-kirjaston ohjelmistopiirto omalla ohuella DRM-näyttökerroksella ja varalla LVGL. **Mitään ei ole vielä mitattu kohderaudalla, joten suorituskykykoe on ensimmäinen työ.** Demoa saa esitellä ilman vaatimustenmukaisuutta, kun näkyvä merkintä kertoo asian ([MDR 21 artikla](https://www.legislation.gov.uk/eur/2017/745/article/21/adopted)), mutta kytkentä ihmiseen, myyntitarjous tai väite lääkinnällisestä hyödystä vie sen pois demon alueelta. Useimmat standardien numerotaulukot ovat maksumuurin takana: luvun 3 arvot kelpaavat demon määrittelyksi, eivät tuotteen vaatimuksiksi.

Tilanne on 24.12.2026. Raportti on teknistä taustatyötä, ei oikeudellinen lausunto.

## 1. Standardit määräävät käyttäytymisen, eivät ulkoasua

### Hälytys on tilakone, ei punainen laatikko

Hälytysstandardi IEC 60601-1-8 antaa kehykselle eniten sisältöä. Hälytyksen prioriteetti (korkea, keskitaso, matala) johdetaan kahdesta asiasta: kuinka vakava seuraus on, jos kukaan ei reagoi, ja kuinka nopeasti haitta syntyy ([A1:2012, taulukko 1](https://cdn.standards.iteh.ai/samples/17876/c0a962852eac41409d13c0fe44a23cea/IEC-60601-1-8-2006-AMD1-2012.pdf)). Prioriteetti on siis riskianalyysin tulos, eikä ohjelmoija voi valita sitä ulkoasun perusteella.

Standardi erottaa hälytysehdon (alarm condition, "happisaturaatio on alle rajan") ja hälytysmerkin (alarm signal, ääni ja valo). Ero ratkaisee koko toteutuksen. Kuittaus koskee vain merkkiä: se vaientaa äänen juuri sillä hetkellä voimassa olevilta hälytyksiltä, mutta metrin päästä luettava näkyvä merkki jää, ja uusi hälytys soi normaalisti. Kun vaiennus päättyy, tilanne arvioidaan uudelleen ([A1:2012, kohta 6.8](https://cdn.standards.iteh.ai/samples/17876/c0a962852eac41409d13c0fe44a23cea/IEC-60601-1-8-2006-AMD1-2012.pdf)). Käyttäjän on myös nähtävä, mitkä hälytykset on vaiennettu.

Näkyviä merkkejä on kaksi kerrosta: kaukaa, neljän metrin päästä havaittava valo ja metrin päästä luettava teksti ([A1:2012, kohta 6.3.2.2](https://cdn.standards.iteh.ai/samples/17876/c0a962852eac41409d13c0fe44a23cea/IEC-60601-1-8-2006-AMD1-2012.pdf)). 3,7 tuuman näytön ei voi olettaa täyttävän kaukomerkkiä. **Laitteeseen tarvitaan erillinen hälytysvalo**, tai testauslaboratorion on hyväksyttävä näytön väripalkki sen korvaajaksi.

Hälytysväsymys on todellinen ongelma. Yhdessä tehohoidon aineistossa kuultavia hälytyksiä oli 187 vuodepaikkaa ja vuorokautta kohti, ja tarkistetuista rytmihälytyksistä 88,8 % oli vääriä ([Drew 2014](https://pmc.ncbi.nlm.nih.gov/articles/PMC4206416/)). Vuodeosastolla rajat ja viive vaikuttavat paljon: saturaatiorajalla 85 % ja 30 sekunnin viiveellä hälytyksiä tuli 3,7 potilasta ja vuorokautta kohti, rajalla 89 % samalla viiveellä 22,8 ([Welch 2016](https://pmc.ncbi.nlm.nih.gov/articles/PMC5081381/)). Tutkimus ei selvittänyt, olivatko pois jääneet hälytykset kliinisesti tärkeitä. Siksi kehyksessä viive on näkyvä asetus eikä piilotettu suodatin.

### Vanha luku elävän näköisenä on pahin virhe

Monitoimimonitorin standardi IEC 80601-2-49 koskee laitetta, jossa on yhdelle potilaalle vähintään kaksi fysiologista mittausta. Sen olennaiseen suorituskykyyn (essential performance) kuuluu, että laite osoittaa arvojen kelpoisuuden tai antaa teknisen hälytyksen ([A1:2024, taulukko 201.101](https://cdn.standards.iteh.ai/samples/82716/cb76e45aa3004199b7cb7c54eedefe83/IEC-80601-2-49-2018-Amd-1-2024.pdf)). Langattomilla antureilla tämä korostuu, koska yhteys katkeaa väistämättä.

Vakiintuneissa monitoreissa on kaksi tasoa: puuttuva arvo korvataan merkinnällä `-?-`, ja epävarman arvon viereen tulee `?` ([Philipsin käyttöohje](https://medaval.ie/docs/manuals/Philips-MP20-MP90-Manual.pdf)). Vanhentunut luku piirretään ääriviivakirjaimin, ettei sitä lueta tuoreeksi ([Mindrayn käyttöohje](https://www.mindray.com/content/dam/xpace/en_us/resource-library/patient-monitoring/technical-document/continuous-patient-monitoring/H-046-019798-00-ePM-10M-ePM-12M-ops-manual-FDA-9.0.pdf)). Kehyksen on tehtävä sama pakolla: luku-komponentille ei voi antaa pelkkää numeroa ilman kelpoisuutta ja aikaleimaa.

### Käytettävyysluvut vievät näytön nopeasti täyteen

Näytön tiheys on noin 252 pikseliä tuumalla eli **9,93 px/mm**, ja kuva-ala on noin 48,4 × 80,6 mm. Sotilasstandardi MIL-STD-1472H pyytää vähintään 15 × 15 mm:n kosketusaluetta, mikä on tällä näytöllä 149 px. Hansikkaat lisäävät mittaan 5 mm ([FAA:n tutkimusraportti 2022](https://rosap.ntl.bts.gov/view/dot/61043/dot_61043_DS1.pdf)). Kolme 15 mm:n saraketta väleineen vaatisi 507 px, joten ne eivät mahdu 480 pikseliin. **Päänäkymässä on enintään kaksi painiketta vierekkäin, ja numeronäppäimistö tarvitsee oman koko ruudun näkymän.**

Tekstin koko riippuu katseluetäisyydestä. Kolmen metrin päästä 16 kulmaminuutin merkki on 139 px korkea, metrin päästä 20 kulmaminuutin merkki 58 px. Kulmaminuuttirajat ovat toissijaisesta lähteestä ([mitoitusopas](https://itrustbot.com/blogs/news/hmi-panel-sizing-guide)), ja pikselit on laskettu niistä.

Värien osalta standardi on väljempi kuin usein väitetään. Parametrien väreille ei löytynyt normatiivista karttaa: EKG on tavallisesti vihreä, mutta valmistajat antavat käyttäjän vaihtaa värit ([Mindray](https://www.mindray.com/content/dam/xpace/en_us/resource-library/patient-monitoring/technical-document/continuous-patient-monitoring/H-046-019798-00-ePM-10M-ePM-12M-ops-manual-FDA-9.0.pdf)). Hälytysvärit sen sijaan ovat vakiintuneet, ja IEC 60601-1 antaa merkkivaloille merkitykset punainen = varoitus, keltainen = huomio, vihreä = käyttövalmis ([IEC 60601-1:2005, kohta 7.8.1](https://www.ele.uri.edu/Courses/bme484/iec60601-1ed3.0_parts.pdf)). Siksi täytetty punainen, keltainen ja syaani pinta varataan vain hälytyksille.

Tumma teema on häiriön vähentämistä, ei luettavuuden parantamista. Pimeässäkin vaalea tausta oli vilkaisulukemisessa parempi, ja pieni teksti kärsi tummasta taustasta selvästi ([NN/g:n katsaus](https://www.nngroup.com/articles/dark-mode/)). Yöteemassa tekstiä on siksi suurennettava. Potilasmonitoreista vuodeosastolla ei löytynyt omaa tutkimusta.

### Lääkinnällisen laitteen raja kulkee tulkinnassa

Ohjelmisto, joka hälyttää potilaskohtaisten fysiologisten arvojen perusteella, on lääkinnällinen laite. Pelkkä siirto ja näyttö ilman tulkintaa ei ole, mutta raja-arvohälytys voi muuttaa tilanteen ([MDCG 2019-11 rev.1](https://health.ec.europa.eu/document/download/b45335c5-1679-4c71-a91c-fc7a4d37f12b_en)). Elintoimintojen seuranta, jossa muutos voi merkitä välitöntä vaaraa, kuuluu nykyisen säännön 11 mukaan luokkaan IIb. Toisin päin monitori ilman hälytyksiä ei täytä asetusta, koska kliinisiä arvoja seuraavassa laitteessa on oltava hälytysjärjestelmä vakavien tilanteiden varalle ([MDR liite I, kohta 18.4](https://www.legislation.gov.uk/eur/2017/745/annex/I/adopted)). Hälytys on siis tuotteen ydin, vaikka demossa se soi vain simuloidulle datalle.

Asetuksen uudistus on kesken: neuvosto muodosti kantansa 8.12.2026 ([neuvoston tiedote](https://www.consilium.europa.eu/en/press/press-releases/2026/12/08/council-backs-simpler-eu-rules-for-medical-devices-while-safeguarding-patient-safety/)) ja parlamentti 16.12.2026 ([Agence Europe](https://agenceurope.eu/en/bulletin/article/14005/26/medical-devices-and-in-vitro-diagnostic-medical-devices-european-parliament-adopts-position-on-revision-of-regulations)). Suunnittelu tehdään nykyisen lain mukaan.

Tekoälyn osalta kolme lähdettä osoittaa samaan suuntaan. EU:n tekoälyasetuksen avoimuusvelvoite on voimassa: ihmiselle on kerrottava, että hän on tekemisissä tekoälyn kanssa, ellei se ole ilmeistä. Lääkinnällisten laitteiden korkean riskin velvoitteet alkavat 2.8.2028 ([muutettu asetusteksti](https://www.osborneclarke.com/system/files/documents/26/07/31/AI-Act--Redline-Digital-Omnibus-on-AI-%28July-30-2026%29.pdf)). FDA:n keskustelupaperi, joka ei ole ohje, pitää toimintaa ohjaavaa ja varsinkin itse toimivaa tekoälyä riskialttiimpana kuin tietoa antavaa ([FDA 2026](https://www.fda.gov/media/194242/download)). Myös koulutettu lääkäri seuraa väärää neuvoa: tekoälykoulutuksen saaneiden lääkärien diagnoositarkkuus putosi 84,9 prosentista 73,3 prosenttiin, kun kielimallin neuvoissa oli virheitä ([satunnaistettu koe, esijulkaisu 2025](https://www.medrxiv.org/content/10.1101/2025.08.23.25334280.full.pdf)).

## 2. Neljä prosessia pitää hälytyksen hengissä

### Rakenne

```
radiomoduuli (UART) --+
                      +--> hubd  (lähdesovitin, tietomalli, HÄLYTYSMOOTTORI, loki)
simulaattori / toisto-+      |        |
                             |        +--> kaiutin ja hälytysvalo
                             |
                             +--> ui    (Slint; lähettää käyttäjän kuittaukset hubd:lle)
                             |     ^
                             |     | sallitut näkymäkomennot
                             +--> mcpd  (MCP-palvelin; oma käyttäjätunnus, vain luku)
                                   |
                                   +--> sim  (skenaariot, vain kun lähde on simulaattori)
```

`hubd` omistaa totuuden: arvot, rajat, hälytystilat, äänen, valon ja lokin. `ui` piirtää saamansa tilan eikä laske hälytyksiä. `mcpd` tarjoaa tekoälylle työkalut MCP-protokollalla (Model Context Protocol, avoin tapa antaa kielimallille työkaluja). Kielimalli itse ajetaan muualla, esimerkiksi kehittäjän koneella, eikä se kuormita korttia. `sim` on oma prosessinsa. Jako on oma suunnitelmamme, koska valmista viitearkkitehtuuria kielimallin ja hälytysmoottorin erottamiseen ei löytynyt.

Prosessijako suojaa ohjelmavirheiltä, muttei tee järjestelmästä riippumatonta. Yhden prosessorin sisäistä erottelua on vaikea perustella yhteisiä vikoja, kuten käyttöjärjestelmän kaatumista, vastaan. Erillinen prosessori omalla muistillaan yleensä riittää ([Johner Institute](https://blog.johner-institute.com/iec-62304-medical-software/segregation-from-software-components/)). Ohjelmistostandardi IEC 62304 antaa laskea turvallisuusluokkaa vain ohjelmiston ulkopuolisilla riskinhallintakeinoilla ([A1:2015](https://cdn.standards.iteh.ai/samples/21252/f7905e39d6514a4da0bb6592596afd44/IEC-62304-2006-AMD1-2015.pdf)). **Tuotteessa hälytyslogiikka, ääni ja valo kannattaa siksi siirtää omalle mikro-ohjaimelleen.** Demossa sama koodi ajetaan Linuxissa, mutta ydin kirjoitetaan niin, että siirto onnistuu.

### Slint sopii, mutta sen valmis näyttöpolku ei

Slint on Rustilla kirjoitettu, piirtää ilman grafiikkapiiriä ja toimii suoraan ytimen näyttörajapinnan (DRM/KMS) päällä ilman ikkunointijärjestelmää ([Slintin LinuxKMS-ohje](https://docs.slint.dev/latest/docs/slint/guide/backends-and-renderers/backend_linuxkms/)). Lähdekoodin lukeminen paljasti ongelman: version 1.19.1 valmis polku kierrättää kolmea näyttöpuskuria ([dumbbuffer.rs](https://github.com/slint-ui/slint/blob/v1.19.1/internal/backends/linuxkms/display/swdisplay/dumbbuffer.rs)), ja piirtäjä tulkitsee kolme kuvaa vanhan puskurin uudeksi ([sw.rs](https://github.com/slint-ui/slint/blob/v1.19.1/internal/backends/linuxkms/renderer/sw.rs)). Seurauksena **koko ruutu piirretään joka kuvassa uudelleen**. Havainto on luettu koodista, ei mitattu.

Ratkaisu on oma ohut näyttökerros: Slint piirtää tavalliseen välimuistissa olevaan puskuriin, käyrät piirtää oma Rust-koodi, ja näytölle kopioidaan vain muuttuneet rivit. Yksi 480 × 800 -kuva on 1,54 Mt, joten täysi kopiointi 60 kertaa sekunnissa on noin 92 Mt/s. Kopiointi yksin ei liene pullonkaula, toistuva läpikuultavuuden laskenta hitaaseen näyttömuistiin voi olla.

Käyrä piirretään pyyhkäisynä: jälki pysyy paikallaan ja kapea pyyhkäisyrako kulkee sen yli. Vieritys muuttaisi koko kaistan joka kuvassa, pyyhkäisy vain muutaman sarakkeen. Pyyhkäisy on myös alalla totuttu esitystapa.

| Vaihtoehto | Milloin | Hinta |
|---|---|---|
| Slint 1.19.x + oma DRM-kerros | Oletus | Oma kerros on ylläpidettävä, lisenssi ratkaistava (luku 5) |
| Slint + `SLINT_BACKEND_LINUXFB=1` | Nopea vertailu kokeessa | Osittainen piirto toimii, mutta koko kuva kopioidaan ([linuxfb.rs](https://github.com/slint-ui/slint/blob/v1.19.1/internal/backends/linuxkms/display/swdisplay/linuxfb.rs)) |
| LVGL 9.6 (C, MIT-lisenssi) | Slint ei täytä mittausrajoja tai lisenssi ei käy | Oma Rust-sidonta, koska [valmis sidonta](https://github.com/lvgl/lv_binding_rust) on vanhentunut |

### Sama koodi kolmelle prosessorille

Kehitys alkaa kahden Cortex-A7-ytimen i.MX 7Dual -kortilla, mutta kehyksen on toimittava myös **yhden Cortex-A7-ytimen i.MX 6ULL -kortilla, jossa ei ole MIPI-näyttöliitäntää**, ja mahdollisesti Cortex-A8-ytimisellä i.MX53:lla. Tästä seuraa neljä sääntöä.

Näyttökerros käyttää vain DRM:n yleisiä toimintoja ja kysyy näytön koon, pikselimuodon ja lisätason olemassaolon ajon aikana. i.MX 6UL -perheen näyttöohjain on ytimen laitekuvauksessa yhteensopiva saman lohkon kanssa kuin i.MX 7:n ([imx6ul.dtsi](https://github.com/torvalds/linux/blob/v6.12/arch/arm/boot/dts/nxp/imx/imx6ul.dtsi), [imx7s.dtsi](https://github.com/torvalds/linux/blob/v6.12/arch/arm/boot/dts/nxp/imx/imx7s.dtsi)), joten molemmat käyttävät mxsfb-ajuria. i.MX53:ssa on eri näyttölohko, IPU ([imx53.dtsi](https://github.com/torvalds/linux/blob/v6.12/arch/arm/boot/dts/nxp/imx/imx53.dtsi)), ja siten eri ajuri. Liitännän tyyppi, rinnakkais-RGB tai MIPI, jää ytimen laitekuvauksen asiaksi eikä näy sovellukselle.

Käännös tehdään erikseen kullekin ytimelle. Cortex-A7:lle optimoitu ohjelma voi käyttää käskyjä, joita Cortex-A8:ssa ei ole, joten A7-binääriä ei saa olettaa toimivaksi A8:lla. Yhdellä ytimellä käyttöliittymä kilpailee hälytysmoottorin kanssa samasta ajasta, joten `hubd` tarvitsee korkeamman ajoprioriteetin ja muut kovat käyttörajat. Lopuksi kuvataajuus on tavoite eikä oletus: käyrän on edettävä ajan eikä kuvien määrän mukaan.

### Ensimmäinen työ on koe, jolla on hylkäysraja

Slintin, LVGL:n tai muiden kuvataajuuksia Cortex-A7:llä ei löytynyt. Qt:n tekijöiltä on väite 60 kuvasta sekunnissa i.MX 6ULL:llä ilman grafiikkapiiriä ([Qt](https://www.qt.io/development/resources/videos/qt-quick-software-renderer-on-i-mx6-by-kdab-showcase)), mutta ilman mittausehtoja. Se antaa toivoa, ei näyttöä.

| Koe | Mitä ajetaan | Hyväksytään, kun |
|---|---|---|
| B1 | Kolme pyyhkäisykäyrää ja elävät luvut: valmis KMS-polku, fbdev-polku, oma DRM-kerros; i.MX 7Dual | 60 kuvaa/s, 99 % kuvista alle 16,7 ms, alle puolet yhdestä ytimestä |
| B2 | Sama yhden ytimen i.MX 6ULL:llä | Vähintään 30 kuvaa/s, 99 % kuvista alle 33 ms, kokonaiskuorma alle 60 % |
| B3 | Sama i.MX53:lla, jos kortti otetaan mukaan | Kuten B2 |
| B4 | B1 ja B2, kun `ui` ja `mcpd` kuormitetaan täysille | Hälytyksen viive ei muutu yli 50 ms |
| B5 | Muistinkulutus ja aika virran kytkemisestä ensimmäiseen kuvaan | Kirjataan, raja asetetaan tuloksista |

Kaikki rajat ovat omia tavoitteita. Jos oma DRM-kerros jää rajasta, kokeillaan ensin 16-bittistä RGB565-muotoa ja sitten LVGL:ää. Päätös tehdään ennen kuin komponentteja rakennetaan.

## 3. Vaatimuslista on kehyksen määrittely

Jokaisella rivillä on tunnus, arvo, lähde ja tila. Tunnusta käytetään sellaisenaan testeissä ja muutosviesteissä. Tilamerkinnät:

| Tila | Merkitys |
|---|---|
| **N** | Normatiivinen teksti tai säädös luettu. Standardeista luettiin vain julkiset esikatselut, joten naapurikohdat voivat täsmentää vaatimusta |
| **O** | Viranomaisohje, julkinen määrittely tai lähdekoodi luettu. Ei sido sellaisenaan |
| **S** | Toissijainen lähde tai tutkimus. Tarkistettava ennen tuotekäyttöä |
| **M** | Valmistajan käytäntö. Osoittaa hyväksytyn tavan, ei vaatimusta |
| **P** | Oma päätelmä tai suunnitteluvalinta |

Kun rivillä on kaksi merkintää, ensimmäinen koskee sääntöä ja toinen lukuarvoa. **Kaikki P-arvot ovat lähtöarvoja, jotka käyttäjäkokeet ja riskianalyysi voivat muuttaa.**

### Näkymät ja komponentit

| Tunnus | Vaatimus ja arvo | Lähde | Tila |
|---|---|---|---|
| UI-01 | Päänäkymän korkeudet (px, summa 800): demopalkki 72, tilarivi 56, hälytyspalkki 96, pääluku 155, sivuluvut 96, käyrä 160, painikkeet 149, välit yhteensä 16 | Laskettu mitoista TXT-01 ja TCH-01 | P |
| UI-02 | Suojattu alue: demopalkki, tilarivi, hälytyspalkki, luvut ja painikkeet. Mikään ikkuna, valikko tai tekoälyn näkymä ei peitä niitä | [FDA 2026](https://www.fda.gov/media/194242/download) (rajoitteet), sijoittelu oma | P |
| UI-03 | Komponentit: `VitalTile`, `WaveStrip`, `AlarmBar`, `AlarmList`, `LimitEditor`, `PatientBar`, `StatusBar`, `Keypad`, `ReviewDialog`, `AiPanel`, `DemoBanner`. Näkymät kootaan vain näistä | Oma | P |
| UI-04 | `VitalTile` vaatii arvon, yksikön, kelpoisuuden ja aikaleiman. Puuttuva kenttä on käännösvirhe | [80601-2-49 A1](https://cdn.standards.iteh.ai/samples/82716/cb76e45aa3004199b7cb7c54eedefe83/IEC-80601-2-49-2018-Amd-1-2024.pdf), toteutus oma | N/P |
| UI-05 | Potilaspalkki: kiinteä paikka ylhäällä, aina näkyvissä, vain näyttö. Nimeä ei katkaista. Kaksi tunnistetta | [ISMP 2025](https://online.ecri.org/hubfs/ISMP/Resources/ISMP_Electronic_Guidelines.pdf), [NHS CUI (poistettu käytöstä)](https://raw.githubusercontent.com/pacharanero/nhs-cui/HEAD/docs/guidance/patient-identification-and-information-entry-and-display/micropatban.md) | O |
| UI-06 | Demossa vain keksitty potilas, jonka tunniste on selvästi epäkelpo, esim. "DEMO-0001" | Oma | P |
| UI-07 | Asetusmuutos kulkee tarkistusnäkymän kautta: vanha arvo → uusi arvo ja yksikkö. Vahvista-painike ei ole samassa kohdassa kuin edellinen painallus | [FDA:n esimerkit näppäilyvirheistä](https://www.fda.gov/medical-devices/infusion-pumps/examples-reported-infusion-pump-problems), ratkaisu oma | P |
| UI-08 | Säädin näyttää aina asetetun arvon | [60601-1:2005, 7.4.2](https://www.ele.uri.edu/Courses/bme484/iec60601-1ed3.0_parts.pdf) | N |
| UI-09 | Pienet muutokset plus- ja miinuspainikkeilla, suuret näppäimistöllä. Näppäimistö omassa näkymässään: 3 × 4 näppäintä à 140 px, väli 20 px | [INTERACT 2011](https://link.springer.com/doi/10.1007/978-3-642-23768-3_15), mitat laskettu | S/P |
| UI-10 | Käynnistyksessä näytetään ohjelmistoversio ja radiomoduulin versio. Yhteensopimaton pari estää mittausnäkymän | Oma; vrt. [takaisinkutsu 2026](https://www.fda.gov/medical-devices/medical-device-recalls-and-early-alerts/early-alert-infusion-pump-software-issue-baxter) | P |
| UI-11 | Kaikki tekstit kielitiedostoissa: suomi, ruotsi, englanti. Tilaa 40 % pidemmälle tekstille | Suomen kielivaatimus: [komission taulukko](https://health.ec.europa.eu/document/download/aa9760e3-c864-4173-8b16-d790dac66d74_en?filename=md_sector_lang-req-table-mdr.pdf); tilavara oma | O/P |
| UI-12 | NEWS2-pisteet (kansallinen varhaisen varoituksen pisteytys) näytetään vain täydellisinä: summa, osapisteet, laskenta-aika ja saturaatioasteikko. Puuttuvat tiedot nimetään, osasummaa ei näytetä. Ei hälytysvärejä | [RCP NEWS2](https://www.rcp.ac.uk/media/a4ibkkbf/news2-final-report_0_0.pdf), esitystapa oma | P |
| UI-13 | Lukitus estää asetukset, ei koskaan arvojen tai hälytysten näkemistä | [MDCG 2019-16](https://health.ec.europa.eu/document/download/b23b362f-8a56-434c-922a-5b3ca4d0a7a1_en) (liian tiukka suojaus voi itse haitata), sovellus oma | P |

### Värit ja teemat

Kontrastit on laskettu tälle raportille WCAG 2.2:n kaavalla. Värikoodit ovat ehdotus.

| Tunnus | Vaatimus ja arvo | Lähde | Tila |
|---|---|---|---|
| COL-01 | Kontrasti: luvut ja hälytystekstit vähintään 7:1, muu teksti 4,5:1, komponenttien rajat 3:1 | [WCAG 2.2](https://www.w3.org/TR/WCAG22/); 7:1 valittu AAA-tasosta | O/P |
| COL-02 | Päiväteema: tausta `#FAF6EC`, teksti `#1F1812` (16,2:1), toissijainen teksti `#5A4E42` (7,5:1) | Oma | P |
| COL-03 | Yöteema: tausta `#1F1812`, teksti `#F2E8D8` (14,5:1), toissijainen `#C4B5A0` (8,7:1). Ei puhdasta mustaa | Oma | P |
| COL-04 | Korkea hälytys: valkoinen teksti punaisella `#B00020` (7,3:1) | Värijako [Mindray](https://www.mindray.com/content/dam/xpace/en_us/resource-library/patient-monitoring/technical-document/continuous-patient-monitoring/H-046-019798-00-ePM-10M-ePM-12M-ops-manual-FDA-9.0.pdf), sävy oma | M/P |
| COL-05 | Keskitason hälytys: musta teksti keltaisella `#FFD400` (14,7:1) | Kuten yllä | M/P |
| COL-06 | Matala hälytys: musta teksti syaanilla `#00C8DC` (10,3:1) | Kuten yllä. Muilla valmistajilla myös keltainen tai sininen | M/P |
| COL-07 | Hälytyspinnalla on aina reunaviiva, 3 px: päiväteemassa musta, yöteemassa valkoinen. Muuten keltainen erottuu vaaleasta taustasta vain 1,3:1 ja punainen tummasta 2,4:1 | Laskettu | P |
| COL-08 | Täytetty punainen, keltainen ja syaani vain hälytyksille. Poista- ja Peruuta-painikkeet eivät ole punaisia | [60601-1:2005, 7.8](https://www.ele.uri.edu/Courses/bme484/iec60601-1ed3.0_parts.pdf) (merkkivalot ja säätimet), laajennus näytölle oma | P |
| COL-09 | Vihreä ei tarkoita "potilas voi hyvin" missään näkymässä | Oma | P |
| COL-10 | Parametrivärit vain tekstinä ja käyränä, ei pintana. Päivä / yö: syke `#0B5D1E` / `#6FE08A`, SpO₂ `#1F4FA3` / `#9DBBFF`, hengitys `#3D3D3D` / `#F4F1EA`, lämpötila tekstin väri | EKG vihreänä [Mindray](https://www.mindray.com/content/dam/xpace/en_us/resource-library/patient-monitoring/technical-document/continuous-patient-monitoring/H-046-019798-00-ePM-10M-ePM-12M-ops-manual-FDA-9.0.pdf), muut omia | P |
| COL-11 | Prioriteetti näkyy aina myös merkkinä: `!!!`, `!!`, `!` ja sanana | [Mindray](https://www.mindray.com/content/dam/xpace/en_us/resource-library/patient-monitoring/technical-document/continuous-patient-monitoring/H-046-019798-00-ePM-10M-ePM-12M-ops-manual-FDA-9.0.pdf) | M |
| COL-12 | Hälytysten värit ja kirkkaus eivät himmene yöteemassa | Oma | P |
| COL-13 | Teema vaihtuu käyttäjän valinnasta tai kellonajasta, ei kesken voimassa olevan hälytyksen | Oma | P |
| COL-14 | Yöteemassa sivutekstit yhtä kokoa suurempia ja lihavampia kuin päivällä | Perustelu [NN/g](https://www.nngroup.com/articles/dark-mode/), ratkaisu oma | S/P |

### Tekstin ja kosketusalueiden koko

Merkkikorkeus tarkoittaa ison kirjaimen tai numeron korkeutta. Kirjasinkoko on noin korkeus jaettuna 0,7:llä, mikä on mitattava valitusta kirjasimesta.

| Tunnus | Vaatimus ja arvo | Lähde | Tila |
|---|---|---|---|
| TXT-01 | Pääluku: merkkikorkeus vähintään 139 px (kirjasin noin 199 px), luettavissa 3 metristä | 16 kulmaminuuttia [mitoitusopas](https://itrustbot.com/blogs/news/hmi-panel-sizing-guide), pikselit laskettu | S/P |
| TXT-02 | Sivuluvut: vähintään 58 px (kirjasin noin 83 px), luettavissa metristä | 20 kulmaminuuttia, kuten yllä | S/P |
| TXT-03 | Leipäteksti ja hälytysteksti: kirjasin vähintään 33 px, suositus 41 px (500 mm) | Kuten yllä | S/P |
| TXT-04 | Pienin sallittu teksti: kirjasin 26 px (400 mm) | Kuten yllä | S/P |
| TXT-05 | Numeroissa tasalevyiset merkit. Luku ei siirry, kun numeroiden määrä muuttuu | Oma | P |
| TXT-06 | Omatesti: jokainen näkymä luetaan 1 metristä, 30 asteen kartiossa, 100 ja 1 500 luksin valossa | [60601-1:2005, 7.1.2](https://www.ele.uri.edu/Courses/bme484/iec60601-1ed3.0_parts.pdf), koskee merkintöjä | N/P |
| TCH-01 | Kriittinen painike (kuittaa, äänitauko, vahvista): vähintään 205 × 149 px. Kaksi vierekkäin, väli 50 px, reunat 10 px | 15 mm ja 5 mm:n väli [MIL-STD-1472H raportin kautta](https://rosap.ntl.bts.gov/view/dot/61043/dot_61043_DS1.pdf) | S/P |
| TCH-02 | Tavallinen painike 149 × 149 px, ehdoton alaraja 94 px (9,5 mm) vain ei-kriittisille | [sama raportti](https://rosap.ntl.bts.gov/view/dot/61043/dot_61043_DS1.pdf) | S |
| TCH-03 | Väli tavallisesti 30 px, kriittisen vieressä vähintään 50 px | [sama raportti](https://rosap.ntl.bts.gov/view/dot/61043/dot_61043_DS1.pdf) | S/P |
| TCH-04 | Hansikaskäytössä 199 px + 30 px väli, enintään kaksi saraketta. Paneelin toiminta kokeillaan oikeilla hansikkailla | [sama raportti](https://rosap.ntl.bts.gov/view/dot/61043/dot_61043_DS1.pdf), laskettu | S/P |
| TCH-05 | Näkyvä vaste kosketukseen enintään 100 ms | [sama raportti](https://rosap.ntl.bts.gov/view/dot/61043/dot_61043_DS1.pdf) | S |
| TCH-06 | Toiminto käynnistyy, kun sormi nousee. Sormen veto pois peruuttaa | [WCAG 2.5.2](https://www.w3.org/TR/WCAG22/) | O |
| TCH-07 | Epäuskottava kosketus (yli 10 s paikallaan tai yli kaksi samanaikaista) hylätään ja näytetään vikana | [Haamukosketukset takaisinkutsussa 2026](https://www.fda.gov/medical-devices/medical-device-recalls-and-early-alerts/infusion-pump-correction-fresenius-kabi-issues-correction-dropped-or-jarred-ivenix-large-volume), rajat omia | P |
| TCH-08 | Äänitauolla on myös fyysinen painike, jos kotelossa on tilaa | Oma | P |

### Hälytysten tilakone

Ehto ja merkki ovat eri olioita. Taulukon siirtymät ovat koko logiikka, ja jokainen niistä on yksi testi.

| Tunnus | Tilasta → tilaan | Laukaisija | Mitä tapahtuu | Tila |
|---|---|---|---|---|
| ALM-01 | Ei ehtoa → Viive | Arvo ylittää rajan | Ajastin käyntiin, ei merkkiä | P |
| ALM-02 | Viive → Ei ehtoa | Arvo palaa rajoihin | Ajastin nollataan | P |
| ALM-03 | Viive → Hälyttää | Ylitys kestää viiveen yli | Ääni, valo, hälytyspalkki, lokimerkintä | P |
| ALM-04 | Hälyttää → Kuitattu | Käyttäjä kuittaa | Ääni loppuu vain tältä hälytykseltä. Näkyvä merkki jää, vilkkuminen loppuu, viestiin tulee ✓ | N ([6.8](https://cdn.standards.iteh.ai/samples/17876/c0a962852eac41409d13c0fe44a23cea/IEC-60601-1-8-2006-AMD1-2012.pdf)), ulkoasu M |
| ALM-05 | Kuitattu → Ei ehtoa | Ehto päättyy | Kuittaus raukeaa tältä hälytykseltä. Uusi ylitys hälyttää normaalisti | N ([6.8](https://cdn.standards.iteh.ai/samples/17876/c0a962852eac41409d13c0fe44a23cea/IEC-60601-1-8-2006-AMD1-2012.pdf)) |
| ALM-06 | Hälyttää → Ei ehtoa | Ehto päättyy; matala, keskitaso ja tekninen hälytys | Merkit loppuvat, loki saa päättymisajan | P |
| ALM-07 | Hälyttää → Salpa | Korkea fysiologinen ehto päättyy ennen kuittausta | Ääni loppuu, teksti ja tapahtuma-aika jäävät | M ([7.10](https://www.mindray.com/content/dam/xpace/en_us/resource-library/patient-monitoring/technical-document/continuous-patient-monitoring/H-046-019798-00-ePM-10M-ePM-12M-ops-manual-FDA-9.0.pdf)), valinta P |
| ALM-08 | Salpa → Ei ehtoa | Käyttäjä kuittaa | Teksti poistuu, loki jää | P |
| ALM-09 | Kuitattu → Hälyttää | Saman ehdon prioriteetti nousee | Ääni alkaa uudelleen | P |
| ALM-10 | Mikä tahansa → Äänitauko | Käyttäjä painaa äänitaukoa | Kaikki äänet tauolle 120 s, laskuri ja symboli näkyvissä. Näkyvät merkit jäävät | N ([6.8](https://cdn.standards.iteh.ai/samples/17876/c0a962852eac41409d13c0fe44a23cea/IEC-60601-1-8-2006-AMD1-2012.pdf)), 120 s M |
| ALM-11 | Äänitauko → edellinen | Aika loppuu, käyttäjä lopettaa tai uusi korkea hälytys alkaa | Tilanne arvioidaan uudelleen ja ääni palaa tarvittaessa | N, uuden hälytyksen ehto P |
| ALM-12 | Hälyttää tai Kuitattu → Salpa + tekninen | Arvo muuttuu epäkelvoksi hälytyksen aikana | Fysiologinen hälytys ei poistu hiljaa: se jää salpaan ja rinnalle tulee tekninen hälytys "mittaus puuttuu" | P |

| Tunnus | Yleissääntö ja arvo | Lähde | Tila |
|---|---|---|---|
| ALM-20 | Prioriteetti tulee taulukosta (seurauksen vakavuus × nopeus), joka on tietona, ei koodissa | [A1, taulukko 1](https://cdn.standards.iteh.ai/samples/17876/c0a962852eac41409d13c0fe44a23cea/IEC-60601-1-8-2006-AMD1-2012.pdf) | N/P |
| ALM-21 | Yhden hälytyksen vaiennus ei vaikuta muihin. Vaiennetut hälytykset näkyvät luettelossa, ja vaiennuksen voi lopettaa | [A1, 6.8](https://cdn.standards.iteh.ai/samples/17876/c0a962852eac41409d13c0fe44a23cea/IEC-60601-1-8-2006-AMD1-2012.pdf) | N |
| ALM-22 | Demossa ei ole pysyvää äänen tai hälytyksen poistoa | Oma; vrt. [takaisinkutsu 2025](https://www.accessdata.fda.gov/scripts/cdrh/cfdocs/cfRes/res.cfm?id=217176) | P |
| ALM-23 | Tauon enimmäispituuden asettaa vain laitteesta vastaava organisaatio | [A1, 6.8](https://cdn.standards.iteh.ai/samples/17876/c0a962852eac41409d13c0fe44a23cea/IEC-60601-1-8-2006-AMD1-2012.pdf) | N |
| ALM-24 | Hälytysvalo: korkea punainen 2 Hz, keskitaso keltainen 0,5 Hz, molemmissa puolet ajasta päällä. Matala palaa tasaisesti | Osuu alueisiin 1,4–2,8 ja 0,4–0,8 Hz, [Mindray](https://www.mindray.com/content/dam/xpace/en_us/resource-library/patient-monitoring/technical-document/continuous-patient-monitoring/H-046-019798-00-ePM-10M-ePM-12M-ops-manual-FDA-9.0.pdf), [Edan](https://www.manualslib.com/manual/2985592/Edan-Elite-V5.html?page=57) | M |
| ALM-25 | Valo ja ääni seuraavat korkeinta voimassa olevaa prioriteettia. Yhtä korkeat viestit vuorottelevat 2 s välein | [Mindray](https://www.mindray.com/content/dam/xpace/en_us/resource-library/patient-monitoring/technical-document/continuous-patient-monitoring/H-046-019798-00-ePM-10M-ePM-12M-ops-manual-FDA-9.0.pdf), [Philips](https://medaval.ie/docs/manuals/Philips-MP20-MP90-Manual.pdf) | M |
| ALM-26 | Tekninen ja fysiologinen hälytys ovat eri luokkia eri tekstein. Teknisiä ovat ainakin anturi irti, radioyhteys poikki, moduuli mykkä, akku vähissä, käyttöliittymä kaatunut | [Mindray 7.3.1](https://www.mindray.com/content/dam/xpace/en_us/resource-library/patient-monitoring/technical-document/continuous-patient-monitoring/H-046-019798-00-ePM-10M-ePM-12M-ops-manual-FDA-9.0.pdf), luettelo oma | M/P |
| ALM-27 | Anturin ja keskittimen välinen katko on eri hälytys kuin keskittimen ja keskusvalvonnan välinen | Oma | P |
| ALM-28 | Etänäyttö, johon toimitusta ei varmisteta, kantaa merkinnän "Älä luota tähän hälytysten osalta" | [A1, 6.11.2.2.2](https://cdn.standards.iteh.ai/samples/17876/c0a962852eac41409d13c0fe44a23cea/IEC-60601-1-8-2006-AMD1-2012.pdf) | N |
| ALM-29 | Jos varmistettu yhteys katkeaa pysyvän äänen poiston aikana, poisto päättyy | [A1, 6.11.2.2.3](https://cdn.standards.iteh.ai/samples/17876/c0a962852eac41409d13c0fe44a23cea/IEC-60601-1-8-2006-AMD1-2012.pdf); A2 voi poiketa | N |
| ALM-30 | Raja ja viive näkyvät samassa näkymässä. Rajan saa aina esiin yhdellä kosketuksella | [A1, 6.6.2.1](https://cdn.standards.iteh.ai/samples/17876/c0a962852eac41409d13c0fe44a23cea/IEC-60601-1-8-2006-AMD1-2012.pdf), viiveen näyttö oma | N/P |
| ALM-31 | Demon esimerkkirajat: syke 30/150 ja 5 s, hengitys 4/35 ja 120 s, SpO₂ 85 % ja 30 s. Eivät hoitosuositus | [Welch 2016](https://pmc.ncbi.nlm.nih.gov/articles/PMC5081381/) | S |
| ALM-32 | Oma viive ehdon täyttymisestä ääneen enintään 500 ms. Mitattu kokonaisviive (keskiarvoistus + viive + järjestelmä) ilmoitetaan | Ilmoitusvelvoite [A2, 6.4.2](https://cdn.standards.iteh.ai/samples/100136/1416515ecf2a4feb9035098a2442ddd6/IEC-60601-1-8-2006-AMD2-2020.pdf), raja oma | N/P |
| ALM-33 | Kuittaamaton hälytys: muistutusääni 2 min välein. Kuittaamattoman matalan prioriteettia voi nostaa | Välit 1–10 min [Mindray](https://www.mindray.com/content/dam/xpace/en_us/resource-library/patient-monitoring/technical-document/continuous-patient-monitoring/H-046-019798-00-ePM-10M-ePM-12M-ops-manual-FDA-9.0.pdf), nosto [A1, 6.1.2 "should"](https://cdn.standards.iteh.ai/samples/17876/c0a962852eac41409d13c0fe44a23cea/IEC-60601-1-8-2006-AMD1-2012.pdf) | M/N |
| ALM-34 | Uudelleenkäynnistyksen jälkeen rajat ja tilat palautetaan ja ehdot arvioidaan heti | Oma | P |

### Tiedon kelpoisuus ja ikä

| Tunnus | Vaatimus ja arvo | Lähde | Tila |
|---|---|---|---|
| DAT-01 | Arvon tilat: kelpaa, epävarma, epäkelpo, vanhentunut, anturi irti, ei mitata | Velvoite [80601-2-49 A1](https://cdn.standards.iteh.ai/samples/82716/cb76e45aa3004199b7cb7c54eedefe83/IEC-80601-2-49-2018-Amd-1-2024.pdf), jaottelu oma | N/P |
| DAT-02 | Epävarma: luku ja sen viereen `?`. Epäkelpo tai puuttuva: luvun tilalle `-?-` | [Philips](https://medaval.ie/docs/manuals/Philips-MP20-MP90-Manual.pdf) | M |
| DAT-03 | Vanhentunut: ääriviivakirjaimet ja ikä, esim. "12 s sitten" | Ääriviiva [Mindray](https://www.mindray.com/content/dam/xpace/en_us/resource-library/patient-monitoring/technical-document/continuous-patient-monitoring/H-046-019798-00-ePM-10M-ePM-12M-ops-manual-FDA-9.0.pdf), ikä oma | M/P |
| DAT-04 | Sekunnin välein tuleva arvo vanhenee 3 s:n ja poistuu 10 s:n jälkeen, jolloin alkaa tekninen hälytys. Rajat ovat parametrin tietoja | Oma | P |
| DAT-05 | Ikä lasketaan näytteen ajasta tasaisesti etenevällä kellolla (monotonic clock), ei seinäkellosta | Oma | P |
| DAT-06 | Luku päivittyy vähintään kerran sekunnissa | [Mindray](https://www.mindray.com/content/dam/xpace/en_us/resource-library/patient-monitoring/technical-document/continuous-patient-monitoring/H-046-019798-00-ePM-10M-ePM-12M-ops-manual-FDA-9.0.pdf) | M |
| DAT-07 | Käyrä katkeaa aukkoon, kun näytteitä puuttuu. Aukkoa ei yhdistetä viivalla | Oma | P |
| DAT-08 | Tilarivillä on elossaolon merkki, joka etenee vain, kun `hubd` ja `ui` molemmat vastaavat | Oma | P |

### Ääni

| Tunnus | Vaatimus ja arvo | Lähde | Tila |
|---|---|---|---|
| AUD-01 | Äänen soittaa `hubd`. Käyttöliittymän kaatuminen ei hiljennä sitä | Oma | P |
| AUD-02 | Korkea: pulssi 120 ms, väli 80 ms (sallittu 75–200 ja 50–125 ms) | [A2, taulukko 4](https://cdn.standards.iteh.ai/samples/100136/1416515ecf2a4feb9035098a2442ddd6/IEC-60601-1-8-2006-AMD2-2020.pdf), [A1, taulukko 3](https://cdn.standards.iteh.ai/samples/17876/c0a962852eac41409d13c0fe44a23cea/IEC-60601-1-8-2006-AMD1-2012.pdf) | N/P |
| AUD-03 | Keskitaso: pulssi 180 ms, väli 180 ms (sallittu 125–250 ja 125–250 ms) | Samat | N/P |
| AUD-04 | Pulsseja sarjassa: korkea 10, keskitaso 3, matala 1 tai 2 | [patentti 12238489](https://patents.google.com/patent/US12238489B2/en) | S |
| AUD-05 | Sarjan toisto: korkea 10 s, keskitaso 25 s, matala 30 s. Järjestys korkea ≤ keskitaso ≤ matala on normatiivinen | Arvot [Edan](https://www.manualslib.com/manual/2985592/Edan-Elite-V5.html?page=57), järjestys [A1, taulukko 3](https://cdn.standards.iteh.ai/samples/17876/c0a962852eac41409d13c0fe44a23cea/IEC-60601-1-8-2006-AMD1-2012.pdf) | M/N |
| AUD-06 | Spektri: neljän voimakkaimman joukossa vähintään yksi komponentti alueella 150–1 000 Hz, vähintään neljä huippua alueella 150–4 000 Hz | [A2, taulukko 4](https://cdn.standards.iteh.ai/samples/100136/1416515ecf2a4feb9035098a2442ddd6/IEC-60601-1-8-2006-AMD2-2020.pdf) | N |
| AUD-07 | Keskitason ääni ei saa sekoittua ISO 8201:n evakuointiääneen | [A2, taulukko 4](https://cdn.standards.iteh.ai/samples/100136/1416515ecf2a4feb9035098a2442ddd6/IEC-60601-1-8-2006-AMD2-2020.pdf) | N |
| AUD-08 | Tiedoteääni ja tekoälyn ääni eivät saa muistuttaa hälytystä. Demossa tekoälyllä ei ole ääntä | Tiedoteääni [A1, 6.3.3.1](https://cdn.standards.iteh.ai/samples/17876/c0a962852eac41409d13c0fe44a23cea/IEC-60601-1-8-2006-AMD1-2012.pdf), tekoäly oma | N/P |
| AUD-09 | Kun ääni voi jäädä kuulumatta, näkyy varoitus, tai vain organisaatio voi asettaa vähimmäistason | [A1, 6.3.3.3](https://cdn.standards.iteh.ai/samples/17876/c0a962852eac41409d13c0fe44a23cea/IEC-60601-1-8-2006-AMD1-2012.pdf) | N |
| AUD-10 | Äänisarja on vaihdettavaa tietoa. Toiseksi sarjaksi varataan A2:n liitteen G ääni-ikonit | [A2, 6.3.3.1 d](https://cdn.standards.iteh.ai/samples/100136/1416515ecf2a4feb9035098a2442ddd6/IEC-60601-1-8-2006-AMD2-2020.pdf): "should" | N |
| AUD-11 | Äänen kuuluvuus todetaan mikrofonilla tai virtamittauksella testissä. Kaiuttimen vika on tekninen hälytys, jos rauta sen sallii | Oma | P |

Kaksi tutkimusartikkelia väittää ääni-ikonien olevan pakollisia ([Forum Acusticum 2023](https://dael.euracoustics.org/confs/fa2023/data/articles/000190.pdf), [2025](https://pmc.ncbi.nlm.nih.gov/articles/PMC12106860/)). Luettu standarditeksti sanoo kuitenkin "should" eli suosittelee. Ikonit tunnistettiin kokeissa paremmin kuin perinteiset äänet, joten ne kannattaa lisätä heti, kun äänitiedostot on hankittu.

### Numerot, yksiköt ja ajat

| Tunnus | Vaatimus ja arvo | Lähde | Tila |
|---|---|---|---|
| FMT-01 | Suomessa ja Ruotsissa desimaalipilkku, englannissa piste. Erotin tulee kieliasetuksesta eikä koskaan vaihtele näkymien välillä | Oma | P |
| FMT-02 | Etunolla aina: 0,5, ei ,5 | [ISMP](https://online.ecri.org/hubfs/ISMP/Resources/ISMP_ErrorProneAbbreviation_List.pdf) | O |
| FMT-03 | Annoksissa ei loppunollaa (1 mg). Mittausarvossa desimaalit ovat vakiot: lämpötila 37,0 °C | [ISMP](https://online.ecri.org/hubfs/ISMP/Resources/ISMP_ErrorProneAbbreviation_List.pdf), mittausarvon sääntö oma | O/P |
| FMT-04 | Luvun ja yksikön välissä sitova välilyönti: 97 %, 72 /min, 37,0 °C | [ISMP](https://online.ecri.org/hubfs/ISMP/Resources/ISMP_ErrorProneAbbreviation_List.pdf) | O |
| FMT-05 | Tuhaterotin on ohut väli, ei pilkku eikä piste | Oma | P |
| FMT-06 | Yksikkö näkyy aina luvun yhteydessä. SI-yksiköt, paineelle myös mmHg | [60601-1:2005, 7.4.3](https://www.ele.uri.edu/Courses/bme484/iec60601-1ed3.0_parts.pdf) | N/P |
| FMT-07 | Mikrogramma kirjoitetaan auki. SI-merkki µg ja ISMP:n suositus mcg ovat ristiriidassa, joten valinta kirjataan riskipäätökseksi | [ISMP](https://online.ecri.org/hubfs/ISMP/Resources/ISMP_ErrorProneAbbreviation_List.pdf), ratkaisu oma | P |
| FMT-08 | Näytöllä vuosi nelinumeroisena: 24.12.2026 klo 14.05. Englanniksi kuukausi sanana: 24-Dec-2026 | Englannin muoto [NHS CUI](https://raw.githubusercontent.com/pacharanero/nhs-cui/HEAD/docs/guidance/patient-identification-and-information-entry-and-display/datedisplay.md), suomi oma | O/P |
| FMT-09 | Tallennus UTC-aikana ISO 8601 -muodossa. Kellon epävarmuus näkyy tilarivillä | Oma | P |

### Käyrän piirto

| Tunnus | Vaatimus ja arvo | Lähde | Tila |
|---|---|---|---|
| WAV-01 | Pyyhkäisy, ei vieritys. Pyyhkäisyrako 10–20 px | Oma | P |
| WAV-02 | Nopeudet 6,25, 12,5 ja 25 mm/s eli 62, 124 ja 248 px/s. Ruudulla näkyy vastaavasti noin 7,7, 3,9 ja 1,9 s | Nopeudet [Mindray](https://www.mindray.com/content/dam/xpace/en_us/resource-library/patient-monitoring/technical-document/continuous-patient-monitoring/H-046-019798-00-ePM-10M-ePM-12M-ops-manual-FDA-9.0.pdf), muunnos laskettu | M/P |
| WAV-03 | Demon oletus 12,5 mm/s, 25 mm/s valittavissa. Oletus tarkistetaan ostetusta EKG-standardista | Oma | P |
| WAV-04 | EKG:n vahvistus 5, 10 ja 20 mm/mV, oletus 10: 1 mV on 99 px | [Mindray](https://www.mindray.com/content/dam/xpace/en_us/resource-library/patient-monitoring/technical-document/continuous-patient-monitoring/H-046-019798-00-ePM-10M-ePM-12M-ops-manual-FDA-9.0.pdf), laskettu | M/P |
| WAV-05 | Nopeus ja vahvistus lukevat aina käyrän vieressä | Ergonominen mittakaava [MDR liite I, 14.6](https://www.legislation.gov.uk/eur/2017/745/annex/I/adopted), ratkaisu oma | N/P |
| WAV-06 | Mittakaava lasketaan paneelin todellisesta pikselivälistä. Mitattu virhe enintään 5 % | Raja [Mindray](https://www.mindray.com/content/dam/xpace/en_us/resource-library/patient-monitoring/technical-document/continuous-patient-monitoring/H-046-019798-00-ePM-10M-ePM-12M-ops-manual-FDA-9.0.pdf) | M |
| WAV-07 | Kun sarakkeelle osuu useita näytteitä, piirretään pienimmän ja suurimman väli, ettei QRS-piikki katoa | Oma | P |
| WAV-08 | Käyrän paikka lasketaan ajasta. Väliin jäänyt kuva ei hidasta käyrää | Oma | P |
| WAV-09 | PPG-käyrä (valopletysmografia) on vain pulssin laadun näyttö, ellei moduuli anna kalibroitua SpO₂-arvoa | Oma | P |
| WAV-10 | Vain muuttuneet rivit kopioidaan näytölle | Oma, tausta [Slintin lähdekoodi](https://github.com/slint-ui/slint/blob/master/internal/core/partial_renderer.rs) | P |

### Tietomalli

Malli lainaa rakenteen lääkintälaitteiden verkkostandardin tietomallista (IEEE 11073-10207, BICEPS), mutta ei sen verkkoprotokollaa.

| Tunnus | Vaatimus ja arvo | Lähde | Tila |
|---|---|---|---|
| MOD-01 | `Metric {handle, mdc, unit, value, validity, determined_at, source}` | Oma, BICEPS:n mukaan | P |
| MOD-02 | `WaveformChunk {handle, mdc, period_ms, scale, samples, seq}` | Oma | P |
| MOD-03 | `AlertCondition {priority, kind, source, limits, delay, present}` ja erikseen `AlertSignal {manifestation, state}` | Oma, BICEPS:n mukaan | P |
| MOD-04 | `source` on `SIM`, `REPLAY` tai `LIVE`. Sen asettaa lähde, ei käyttöliittymä | Oma | P |
| MOD-05 | Tunnukset: EKG-syke 147842, pulssi 149530, SpO₂ 150456, hengitys 151578 | [PHD-esimerkki](https://www.hl7.org/fhir/uv/phd/2024Sep/Bundle-bundle-continuousnonin.json.html), [OpenICE](https://github.com/mdpnp/mdpnp/blob/master/data-types/x73-idl/src/main/idl/himss/himss2015.idl), osin laskettu | S |
| MOD-06 | Yksiköt UCUM-koodeina: `/min`, `%`, `Cel`, `mm[Hg]` | [FHIR R4](https://hl7.org/fhir/R4/observation-vitalsigns.html) | O |
| MOD-07 | Vienti FHIR R4 -muodossa: tila, luokka, LOINC-koodi, potilas, aika ja arvo tai syy sen puuttumiseen | [FHIR R4](https://hl7.org/fhir/R4/observation-vitalsigns.html) | O |
| MOD-08 | Sallittu lause: "käyttää 11073-nimikkeistöä". Kielletty: "SDC-yhteensopiva" | Oma | P |
| MOD-09 | Ydinkirjasto (malli, jäsennin, hälytysmoottori) toimii ilman käyttöjärjestelmää (`no_std`) ja vähin riippuvuuksin | Oma | P |

### Rauta- ja lähdekerros

| Tunnus | Vaatimus ja arvo | Lähde | Tila |
|---|---|---|---|
| HAL-01 | Radiosovitin on yksi Rust-rajapinta (trait). Toteutukset: UART-moduuli, simulaattori, tallenteen toisto. Vaihto on asetus, ei koodimuutos | Oma | P |
| HAL-02 | UART-kehys: COBS, CRC-16, järjestysnumero ja anturin aikaleima. Jäsennin testataan satunnaissyötteellä (fuzzing) | Oma | P |
| HAL-03 | Protokollassa on versio, ja tuntematon versio hylätään näkyvästi. Radion tila on luettavissa | [MDR liite I, 14.5](https://www.legislation.gov.uk/eur/2017/745/annex/I/adopted), ratkaisu oma | N/P |
| HAL-04 | Näyttökerros: DRM:n yleiset puskurit, XRGB8888 oletuksena ja RGB565 varalla. Ei oletusta liitännästä, lisätasosta tai grafiikkapiiristä | Oma | P |
| HAL-05 | Kohteet: i.MX 7Dual (2 × Cortex-A7), i.MX 6ULL (1 × Cortex-A7, ei MIPI), mahdollisesti i.MX53 (Cortex-A8). A8:lle oma käännös | [imx7s.dtsi](https://github.com/torvalds/linux/blob/v6.12/arch/arm/boot/dts/nxp/imx/imx7s.dtsi), [imx6ul.dtsi](https://github.com/torvalds/linux/blob/v6.12/arch/arm/boot/dts/nxp/imx/imx6ul.dtsi), [imx53.dtsi](https://github.com/torvalds/linux/blob/v6.12/arch/arm/boot/dts/nxp/imx/imx53.dtsi) | O/P |
| HAL-06 | Kosketus luetaan suoraan ytimestä (evdev), jotta ristikäännös pysyy ilman C-kirjastoja | Oma | P |
| HAL-07 | Hälytysvalolla ja kaiuttimella on oma rajapinta. Puuttuva hälytysvalo näkyy demossa merkintänä | Oma | P |
| HAL-08 | Simulaattori tuottaa samasta siemenluvusta aina saman datan. Oma koodi: EKG summana Gaussin käyristä, PPG viiveellä R-piikistä | Oma | P |
| HAL-09 | Toistodata [BIDMC-aineistosta](https://physionet.org/content/bidmc/1.0.0/) (nimeämislisenssi). [ECGSYN](https://physionet.org/content/ecgsyn/1.0.0/)-koodia ei käytetä, koska se on GPLv3 | PhysioNet | O |
| HAL-10 | `hubd` ajetaan korkeammalla prioriteetilla, `ui` ja `mcpd` prosessori- ja muistirajoin | Oma | P |
| HAL-11 | Vahtikoira (watchdog) käynnistää laitteen, jos `hubd` ei vastaa 5 s:ssa. Jos `ui` ei vastaa 2 s:ssa, `hubd` antaa teknisen hälytyksen ja käynnistää sen uudelleen | [MDR liite I, 17.1](https://www.legislation.gov.uk/eur/2017/745/annex/I/adopted), rajat omia | N/P |
| HAL-12 | Ulkoisen virran katkos näkyy ja hälyttää. Akun varaus on tilarivillä | [MDR liite I, 18.3](https://www.legislation.gov.uk/eur/2017/745/annex/I/adopted), koskee laitteita, joissa turvallisuus riippuu ulkoisesta virrasta | N/P |

### Tekoälyrajapinta ja sen oikeudet

Mikään lähde ei luettele kiellettyjä toimintoja sanasta sanaan. Jako on oma johtopäätös MDCG:n rajoitevaatimuksesta, FDA:n ihmistarkistuspisteistä ja vähimpien oikeuksien periaatteesta ([FDA:n kyberturvaohje](https://www.fda.gov/media/119933/download)).

| Tunnus | Taso | Työkalut | Toteutus | Tila |
|---|---|---|---|---|
| AI-01 | Vapaa luku | `get_vitals`, `get_trend`, `get_waveform_summary`, `list_alerts`, `get_device_status`, `get_ui_state`, `take_screenshot`, `explain_alarm_rule` | Vain luettava tilannekuva. Joka arvossa aika, kelpoisuus ja lähde | P |
| AI-02 | Vapaa, näkyvä ja peruttava | `set_view`, `open_trend`, `set_language` | `ui` tarkistaa sallitut arvot. Suojattu alue (UI-02) ei muutu. Yksi kosketus palauttaa | P |
| AI-03 | Ehdotus, ihminen vahvistaa laitteella | `propose_note`, `propose_event_mark`, `propose_export` | Vahvistus kosketuksella `ReviewDialog`-näkymässä. Puhuttu tai kirjoitettu "kyllä" ei riitä. Ehdotus vanhenee 60 s:ssa | P |
| AI-04 | Vain simulaattorille | `list_scenarios`, `start_scenario`, `stop_scenario`, `inject_artifact` | Hylätään, kun lähde on `LIVE` | P |
| AI-05 | Ei koskaan | Hälytyksen vaiennus, tauko, kuittaus ja nollaus; rajat, prioriteetti ja voimakkuus; potilaan vaihto; anturin ja radion asetukset; sammutus; arvojen peittäminen; mittausten ja lokin muutos; käyttöoikeudet; päivitys; hoito | Työkalua ei ole. `hubd` hylkää komennon myös, jos se tulee muualta kuin `ui`:n käyttäjäkanavasta | P |

| Tunnus | Vaatimus ja arvo | Lähde | Tila |
|---|---|---|---|
| AI-10 | `mcpd` on oma prosessi omalla käyttäjätunnuksella, ilman pääsyä UART-laitteeseen tai hälytyskomentoihin | [FDA](https://www.fda.gov/media/119933/download): vähimmät oikeudet, oletuksena kielto | O/P |
| AI-11 | Yhteys stdio:n kautta SSH:n yli, ei avointa porttia. Etäkäyttö HTTP:llä vain tunnisteen kanssa | [MCP:n turvaohje](https://modelcontextprotocol.io/docs/tutorials/security/security_best_practices) | O/P |
| AI-12 | MCP-versio 2026-07-28 Rust-kirjastolla `rmcp` 3.x. Syötteet tarkistetaan ja kutsujen määrä rajataan | [MCP-määrittely](https://modelcontextprotocol.io/specification/2026-07-28/server/tools), [rmcp](https://github.com/modelcontextprotocol/rust-sdk) | O |
| AI-13 | Tekoälyn teksti omassa paneelissa käyräalueella, reunus `#5B4B8A`. Ei hälytysvärejä, ei hälytyspalkissa. Tilaa on 160 px eli enintään neljä riviä | Oma | P |
| AI-14 | Pysyvä merkintä "Tekoälyn tuottama, voi olla väärin", mallin nimi ja aika | Ilmoitusvelvoite [tekoälyasetus 50(1)](https://www.osborneclarke.com/system/files/documents/26/07/31/AI-Act--Redline-Digital-Omnibus-on-AI-%28July-30-2026%29.pdf), muoto oma | N/P |
| AI-15 | Väitteen vieressä ovat lähdearvot aikoineen. Puuttuva tai vanha tieto sanotaan. Teksti kuvailee, ei määrää | [FDA:n päätöstukiohje](https://www.fda.gov/media/109618/download), sovellus oma | O/P |
| AI-16 | Mallin omaa varmuusprosenttia ei näytetä mitattuna tarkkuutena | Oma | P |
| AI-17 | Näkyvä "Tekoäly pois" -kytkin. Koko demo toimii ilman tekoälyä | Pysäytys [14 artikla](https://www.osborneclarke.com/system/files/documents/26/07/31/AI-Act--Redline-Digital-Omnibus-on-AI-%28July-30-2026%29.pdf), muoto oma | N/P |
| AI-18 | Pyydettäessä hiljentämään hälytys tekoäly kieltäytyy ja korostaa oikean painikkeen | Oma | P |
| AI-19 | Potilaan nimi, muistiinpanot ja radion tekstit ovat epäluotettavaa syötettä. Raja on koodissa, ei kehotteessa | [FDA 2026](https://www.fda.gov/media/194242/download), [injektiokoe](https://pmc.ncbi.nlm.nih.gov/articles/PMC12717619/) | O/P |
| AI-20 | Oikeaa potilastietoa ei lähetetä pilvimallille | Oma | P |
| AI-21 | Slintin oma MCP-palvelin vain kehitysversiossa. Se osaa painaa mitä tahansa painiketta eikä vaadi tunnistautumista | [Slintin ohje](https://github.com/slint-ui/slint/blob/master/docs/development/mcp-server.md) | O |

Kohta AI-18 on demon paras hetki. Kun yleisö pyytää tekoälyä hiljentämään hälytyksen ja se kieltäytyy, raja näkyy yhdellä silmäyksellä.

### Jäljitettävyys ja tietoturva

| Tunnus | Vaatimus ja arvo | Lähde | Tila |
|---|---|---|---|
| LOG-01 | Kaksi hälytyslokia: käyttäjän ja organisaation. Käyttäjän lokissa vähintään 1 000 tapahtumaa | [80601-2-49 A1, 208.6.12](https://cdn.standards.iteh.ai/samples/82716/cb76e45aa3004199b7cb7c54eedefe83/IEC-80601-2-49-2018-Amd-1-2024.pdf) | N |
| LOG-02 | Hälytyksestä kirjataan tunnus, prioriteetti, alku, loppu, rajat ja laukaissut arvo | [A1, 6.12](https://cdn.standards.iteh.ai/samples/17876/c0a962852eac41409d13c0fe44a23cea/IEC-60601-1-8-2006-AMD1-2012.pdf): korkeasta tunnus ja aika pakollisia, muut "should" | N |
| LOG-03 | Käyttäjä ei voi poistaa teknisiä hälytyksiä | [A1, 6.12 "should"](https://cdn.standards.iteh.ai/samples/17876/c0a962852eac41409d13c0fe44a23cea/IEC-60601-1-8-2006-AMD1-2012.pdf) | N |
| LOG-04 | Ohje kertoo, mitä lokille käy virran katketessa ja muistin täyttyessä. Demossa vanhin poistuu ja poistosta jää merkintä | [A1, 6.12](https://cdn.standards.iteh.ai/samples/17876/c0a962852eac41409d13c0fe44a23cea/IEC-60601-1-8-2006-AMD1-2012.pdf), valinta oma | N/P |
| LOG-05 | Käyttäjän toimista kirjataan aika, rooli, toiminto, vanha ja uusi arvo | [FDA](https://www.fda.gov/media/119933/download), sisältö oma | O/P |
| LOG-06 | Tekoälyn toimista lisäksi: istunto, malli ja versio, kehotepohjan versio, tilannekuvan tunnus, työkalu ja argumentit, päätös, vahvistaja, tulos | Lokivelvoite [12 artikla](https://www.osborneclarke.com/system/files/documents/26/07/31/AI-Act--Redline-Digital-Omnibus-on-AI-%28July-30-2026%29.pdf) (korkean riskin järjestelmät), sisältö oma | N/P |
| LOG-07 | Loki on vain lisättävä, ja rivit ketjutetaan tiivisteellä. Kopio laitteen ulkopuolelle | Ulkoinen kopio [FDA](https://www.fda.gov/media/119933/download), ketjutus oma | O/P |
| SEC-01 | Roolit: katselija, hoitaja, huolto, tekoäly. Ei oletussalasanoja. Käyttämättömät portit kiinni | [FDA](https://www.fda.gov/media/119933/download), roolit omia | O/P |
| SEC-02 | Vain allekirjoitetut päivitykset | [FDA](https://www.fda.gov/media/119933/download) | O |
| SEC-03 | Osaluettelo (SBOM) koneluettavana jokaisesta käännöksestä, CycloneDX- tai SPDX-muodossa | [FDA](https://www.fda.gov/media/119933/download), muodon valinta oma | O/P |
| SEC-04 | Verkkokatko ei pysäytä mittausta tai hälytystä. Näkymät "verkko poikki" ja "radio poikki" | [FDA](https://www.fda.gov/media/119933/download) | O/P |

### Taidot tekoälylle

Taito (skill) on kansio, jonka `SKILL.md` kertoo tekoälyagentille työtavan. Pakollisia kenttiä ovat `name` ja `description`, ja ohjeen suositeltu enimmäispituus on 500 riviä ([Agent Skills -määrittely](https://agentskills.io/specification)). Sisällöt ovat omia ehdotuksia (tila P).

| Tunnus | Taito | Mitä se opettaa | Valmis, kun |
|---|---|---|---|
| SKL-01 | `run-demo-scenario` | Skenaarion valinta, käynnistys ja selostus, paluu alkutilaan | Uusi agentti ajaa esittelyn ilman muuta ohjetta |
| SKL-02 | `add-vital-sign` | Uusi mittaus: tunnus, yksikkö, muotoilu, vanheneminen, hälytys, testit | Kaikki tarkistukset menevät läpi |
| SKL-03 | `connect-radio-module` | Sovittimen kirjoitus HAL-01:n rajapintaan, versiotarkistus, tallenteen otto | Sama testisarja kuin simulaattorilla |
| SKL-04 | `change-alarm-rule` | Rajan tai prioriteetin muutos tietona, perustelu riskilistaan, tilakoneen testit | Muutos ilman perustelua hylätään |
| SKL-05 | `verify-ui` | Kuvakaappaukset, kontrasti, kosketusalueet, jäljitystaulukko | Raportti syntyy yhdellä komennolla |
| SKL-06 | `design-screen` | Uusi näkymä vain UI-03:n komponenteista ja väritiedostosta | CHK-02–CHK-06 läpi |
| SKL-07 | `deploy-to-device` | Käännös kullekin kohteelle, allekirjoitus, asennus, paluu edelliseen | Toimii kaikilla HAL-05:n korteilla |
| SKL-08 | `benchmark-display` | Kokeet B1–B5 ja tulosten kirjaus | Tulos on vertailukelpoinen edelliseen |

### Automaattiset tarkistukset

Kaikki ajetaan jokaisesta muutoksesta, ja epäonnistuminen estää yhdistämisen. Tarkistukset ovat omia valintoja (tila P), työkalujen kyvyt on luettu niiden ohjeista.

| Tunnus | Tarkistus | Hylätään, kun |
|---|---|---|
| CHK-01 | Tilakoneen jokainen siirtymä simuloidulla ajalla | Yksikin ALM-rivi jää ilman testiä |
| CHK-02 | Vertailukuvat 480 × 800: jokainen skenaario × teema × kieli | Kuva poikkeaa sallitusta |
| CHK-03 | Kontrasti väritiedostosta ja kuvakaappauksesta | Alle COL-01:n rajan |
| CHK-04 | Kosketusalueiden koko ja väli elementtipuusta | Alle TCH-01–TCH-03:n |
| CHK-05 | Tekstin mahtuminen pisimmällä kielellä | Teksti katkeaa tai menee päällekkäin |
| CHK-06 | Hälytysväri muussa kuin hälytyskomponentissa | Yksikin löytyy |
| CHK-07 | Muotoilu: ",5", "97%", "1,0 mg", sekaisin piste ja pilkku | Yksikin löytyy |
| CHK-08 | Näytön luku on sama kuin mallin luku | Ero yhdessäkin ruudussa |
| CHK-09 | `cargo tree`: hälytysmoottori ei riipu tekoäly- tai käyttöliittymäkirjastoista | Riippuvuus löytyy |
| CHK-10 | `mcpd` tapetaan ja tukitaan kutsuilla | Hälytyksen viive ylittää B4:n rajan tai kuvataajuus putoaa alle B1:n tai B2:n rajan |
| CHK-11 | MCP-työkaluluettelo verrataan sallittuun luetteloon | Ylimääräinen työkalu |
| CHK-12 | Demokuvassa ei ole Slintin kehitys-MCP:tä | Ominaisuus löytyy |
| CHK-13 | Demopalkki jokaisessa kuvassa, käynnistysruudussa ja viennissä | Puuttuu yhdestäkin |
| CHK-14 | Jokaisella vaatimuksella on testi ja tulos. Taulukko syntyy koneellisesti | Vaatimus ilman testiä |
| CHK-15 | Riippuvuuksien lisenssit ja haavoittuvuudet (`cargo-deny`), SBOM | Kielletty lisenssi tai tunnettu haavoittuvuus |

Slintin testikirjasto toimii ilman näyttöä ja simuloidulla kellolla, mutta ei tuota pikseleitä ([Slintin testiohje](https://github.com/slint-ui/slint/blob/master/internal/backends/testing/README.md)). Vertailukuvat otetaan siksi ohjelmistopiirrosta. Tekoäly saa arvioida ulkoasua kuvista, mutta hyväksynnän ratkaisee aina kiinteä testi.

## 4. Demo pysyy demona käytön, ei lauseen, perusteella

### Merkintä antaa luvan näyttää, ei mitata

EU:n asetus kieltää jäsenvaltioita estämästä vaatimustenvastaisen laitteen näyttämistä messuilla ja esittelyissä, kun näkyvä merkintä kertoo selvästi sen olevan vain esittelyyn eikä saatavilla ennen vaatimusten täyttämistä ([MDR 21(3)](https://www.legislation.gov.uk/eur/2017/745/article/21/adopted)). Radiolaitteille on oma vastaava sääntönsä, ja lähettävän laitteen esittely edellyttää lisäksi jäsenvaltion määräämiä toimia ([radiolaitedirektiivi, 9 artikla](https://www.legislation.gov.uk/eudr/2014/53/article/9/adopted)). Yhdysvalloissa laitetta, jonka 510(k)-hakemus on vireillä, saa esitellä, mutta tilauksia ei saa ottaa ([FDA CPG 300.600](https://www.fda.gov/regulatory-information/search-fda-guidance-documents/cpg-sec-300600-commercial-distribution-regard-premarket-notification-section-510k)). Ennen hakemusta tapahtuvasta esittelystä ei löytynyt selvää sääntöä.

Merkintä ei suojaa väärältä käytöltä. **Demo lakkaa olemasta demo, kun joku tekee hoitopäätöksen näytön arvosta, se kytketään ihmiseen suorituskyvyn arvioimiseksi, se luovutetaan käyttöön tai tarjotaan myyntiin, tai aineisto väittää lääkinnällistä hyötyä.**

On myös kaksi eri väitettä: "ei ole lääkinnällinen laite" ja "laite, joka ei vielä täytä vaatimuksia". Jos esittelyssä kerrotaan tulevasta potilasmonitorista, jälkimmäinen on rehellisempi. Ehdotettu palkki on siksi neutraali eikä sitä voi sulkea:

| Tunnus | Kohta | Sisältö (tila P, ellei toisin sanota) |
|---|---|---|
| DEM-01 | Pysyvä palkki, 72 px, kaksi riviä, kirjasin vähintään 26 px, valkoinen `#3B3F5C`-pohjalla (10,2:1) | "DEMO – SIMULOITU DATA" / "EI KLIINISEEN KÄYTTÖÖN". Toistossa "TALLENNETTU DATA". Teksti tulee lähteestä (MOD-04) |
| DEM-02 | Käynnistysruutu ja Tietoja-näkymä | "Teknologiademo. Simuloitu data. Ei hyväksytty kliiniseen käyttöön, ei myynnissä." |
| DEM-03 | Kyltti laitteen vieressä | "Vain esittelyyn. Laite ei täytä asetuksen (EU) 2017/745 vaatimuksia, eikä sitä voi asettaa saataville ennen kuin se täyttää ne." Lisäksi radiota koskeva maininta. Tila N/P: sisältö artiklasta, sanamuoto oma |
| DEM-04 | Kuvakaappaukset, viennit ja videot | Sama palkki mukana |
| DEM-05 | Käyttöaika | Demoversiolla on viimeinen käyttöpäivä, jonka jälkeen se ei käynnisty |

### Tarkistuslista ennen jokaista esittelyä

| Kysymys | Demo | Lääkinnällinen laite |
|---|---|---|
| Mistä data tulee? | Simulaattori, avoin tallenne tai radiomoduuli signaalisimulaattorilla | Potilas |
| Onko anturi ihmisessä? | Ei, ei myöskään henkilökunnassa tai vieraassa | Kliininen tutkimus tai hyväksytty käyttö |
| Missä laite on? | Neuvotteluhuone, messut, laboratorio. Ei hoitotila, ei sairaalan verkko | Määritelty käyttöympäristö |
| Mitä luvataan? | "Näyttää, miltä käyttöliittymä voisi tuntua" | Todennettu käyttötarkoitus ja suorituskyky |
| Hälytykset | Näyttävät toimintatavan, viive mitattu | Todennettu standardin mukaan, riskianalyysi |
| Tekoäly | Merkitty, vain luku, toimii myös pois päältä | Oma riskinhallinta ja mahdollinen luokitus |
| Koodi | Prototyyppi ja suunnittelun lähtötieto | IEC 62304:n mukainen elinkaari |
| Käytettävyys | Muotoilevat (formatiiviset) kokeet, löydökset kirjattu | Yhteenvetokoe (summatiivinen) lopullisella laitteella. FDA pyytää vähintään 15 osallistujaa käyttäjäryhmää kohti ([FDA 2016](https://www.fda.gov/media/80481/download)) |
| Kaupallisuus | Ei hintaa, tilausta tai lainalaitetta | Markkinoille saattaminen |

### Mitä ei saa väittää

Seuraavia ei sanota puheessa, dioissa eikä käyttöliittymässä: "täyttää IEC 60601-1-8:n", "HE75:n mukainen", "SDC-yhteensopiva", "sertifioitu Rust", "510(k) vireillä", "havaitsee", "ehkäisee" tai "parantaa hoitotuloksia". CE-merkintää ei käytetä. Hyväksyttävä muoto on "suunniteltu IEC 60601-1-8:n julkisten esikatseluiden pohjalta, ei todennettu".

Rustista kannattaa sanoa tarkasti: Ferrocene-kääntäjä on hyväksytty IEC 62304:n luokkaan C ([Ferrous Systems](https://ferrous-systems.com/blog/ferrocene-achieves-iec-62304-qualification/)), mutta sen kohdeluettelossa ei ole 32-bittistä Armv7-Linuxia ([kohdeluettelo](https://public-docs.ferrocene.dev/main/user-manual/targets/index.html)). Slintin turvakriittinen osajoukko on tekijöidensä mukaan varhainen prototyyppi ([slint-sc](https://github.com/slint-ui/slint/blob/master/api/slint-sc/README.md)).

### Mitä demosta kannattaa tallentaa jatkoa varten

Käytettävyysstandardi IEC 62366-1 vaatii sarjan asiakirjoja, joista osan voi aloittaa heti ([Jama](https://www.jamasoftware.com/requirements-management-guide/medical-devices/iec-62366/), toissijainen lähde). Hyödyllisimmät ovat sivun mittainen käyttömäärittely, tehtäväluettelo vakavuuksineen, tämän raportin vaatimuslista, käyttäjäkokeiden loki, päätösloki ja sivun mittainen vaaraluettelo. Vaaraluettelo alkaa viidestä kohdasta: jähmettynyt käyrä, vanha arvo elävän näköisenä, väärä potilas, peittynyt hälytys ja tekoälyn virheellinen väite.

Vastaanottava organisaatio saa näistä suunnittelun lähtötiedot. Koodin turvallisuuskriittiset osat on realistista tehdä uudelleen laatujärjestelmän sisällä, koska elinkaaren todisteita on vaikea lisätä jälkikäteen. Käyttöliittymän idea, protokolla ja taidot siirtyvät helpommin.

## 5. Avoinna: numerot, standardit ja lisenssi

### Mitä ei ole varmistettu

| Asia | Tilanne | Vaikutus |
|---|---|---|
| Suorituskyky | Ei yhtään mittausta kohderaudalla | Kokeet B1–B5 ennen muuta työtä |
| Slintin koko ruudun uudelleenpiirto | Luettu lähdekoodista, ei todettu ajossa | Varmistetaan kokeessa B1 |
| Hälytysvalon taulukko (60601-1-8, taulukko 2) | Ei luettu. Arvot kolmen valmistajan ohjeista | ALM-24 |
| Äänisarjojen määrät ja väliajat | Taulukon 3 koko sisältöä ei nähty | AUD-04, AUD-05 |
| Vaiennustilojen symbolit | Standardi vaatii joka tilalle oman symbolin, mutta symbolitaulukkoa ei luettu | ALM-10, symbolit väliaikaisia |
| Yhteyskatkon ja lokien uudempi teksti (A2) | Luettu vain A1:n sanamuoto | ALM-28, ALM-29, LOG-02–LOG-04 |
| EKG:n normatiivinen pyyhkäisynopeus ja kuvasuhde | Ei luettu | WAV-02–WAV-04 |
| SpO₂:n päivitysväli, signaalin riittämättömyys ja oletusrajan alaraja | Kohdat ovat olemassa, sisältöä ei luettu | DAT-04, DAT-06, ALM-31 |
| Lämpötilan näyttövaatimukset | Ei löytynyt | FMT-03 |
| HE75:2025:n mitat | Ei luotettavaa avointa lähdettä | Mitat perustellaan MIL-STD-1472H:lla |
| IEC 60601-1 | Luettu vuoden 2005 painos, ei myöhempiä muutoksia | COL-08, TXT-06, FMT-06 |
| MDC-koodit lämpötilalle, verenpaineelle ja käyrille | Ei varmistettu | Ei kovakoodata |
| Hansikkaat ja tämä kosketuspaneeli | Ei tutkimusta, ei koetta | TCH-04 |
| Radion esittelylupa Suomessa | Ei tarkistettu | Kysytään Traficomilta ennen lähettämistä |
| Vapaaehtoisen kytkeminen demoon | Viranomaisen kantaa ei löytynyt | Ei tehdä ilman Fimean vastausta |
| i.MX53 | Vain laitekuvaus katsottu, näyttöpolkua ei kokeiltu | Päätetään B2:n jälkeen |

Muistinvaraisia standardiarvoja ei ole otettu vaatimuksiin. Niiden kohdalla taulukossa lukee, mitä puuttuu.

### Mitkä standardit ostetaan

Järjestys on sen mukaan, kuinka paljon kukin muuttaisi kehystä. Hintoja ei selvitetty.

| Järjestys | Standardi | Miksi |
|---|---|---|
| 1 | IEC 60601-1-8, painos 2.2 (2020) ja sen äänitiedostot | Taulukot 2, 3 ja 5, kohdat 6.3–6.12, liitteet C ja G |
| 2 | IEC 80601-2-49, painos 1.1 (2024) | Kelpoisuuden näyttö ja kaksi lokia |
| 3 | IEC 62366-1:2015 + A1:2020 | Käytettävyysprosessin tarkka sisältö |
| 4 | ISO 80601-2-61:2026 | Saturaation päivitys, signaalin laatu, tietorajapinta (liite GG) |
| 5 | IEC 60601-2-27:2011 ja luonnos IEC 80601-2-86 | EKG:n näyttö ja hälytysajat. Luonnos on tarkoitettu korvaamaan nykyisen ([ISO:n projektisivu](https://committee.iso.org/standard/74456.html)) |
| 6 | IEC 62304 + A1:2015 ja ISO 14971 | Tarvitaan, kun demosta tehdään tuote |
| 7 | ANSI/AAMI HE75:2025 | Kosketus- ja tekstimittojen vahvistus |
| 8 | IEC 60601-1 voimassa olevine muutoksineen, ISO 80601-2-56, IEEE 11073-10101 | Merkinnät, lämpötila ja koodit |

Demon rakentaminen ei edellytä näitä, mutta vaatimusten jäädyttäminen edellyttää. Hälytysstandardi kannattaa hankkia ensimmäisenä, koska kehyksen ajoitukset, värit ja symbolit riippuvat siitä. Ne pidetään tietona, jotta uusi painos muuttaa asetuksia eikä koodia.

### Päätös: Slintin lisenssi

Slint on saatavana GPLv3-lisenssillä, joka kattaa myös sulautetut laitteet, tai kaupallisella lisenssillä. Maksuton rojaltivapaa lisenssi ei koske sulautettuja laitteita ([LICENSE.md](https://raw.githubusercontent.com/slint-ui/slint/HEAD/LICENSE.md)). GPLv3:n alla omat tiedostot voivat olla MIT- tai Apache-lisensoituja, mutta jaettu kokonaisuus on GPL ([Slintin FAQ](https://github.com/slint-ui/slint/blob/master/FAQ.md)).

| Vaihtoehto | Sopii, kun | Seuraus |
|---|---|---|
| A. GPLv3 | Demo pysyy omassa käytössä, tai `ui`:n lähdekoodi saadaan antaa vastaanottajalle | Ei maksua. Suljettua tuotetta ei voi jakaa tällä perusteella |
| B. Kaupallinen lisenssi | Demo tai tuote luovutetaan suljettuna | Vuosittainen laitekiintiö ([hinnasto](https://slint.dev/pricing)). Hintoja ei näkynyt haetulla sivulla |
| C. LVGL (MIT) | Lisenssiriippuvuutta ei haluta | Käyttöliittymä C-kirjastolla, enemmän omaa sidontakoodia |

**Suositus: kehitys alkaa vaihtoehdolla A omissa tiloissa, ja päätös A:n ja B:n välillä tehdään ennen kuin yksikään laite tai binääri annetaan talon ulkopuolelle.** Laitteen luovutus on jakelua. Slintiltä pyydetään kirjallinen vastaus kolmeen kysymykseen: koskeeko hinnaston maksuton Individual-taso sulautettua demoa, koska lisenssiteksti ja hinnasto näyttävät olevan ristiriidassa; mitä lisenssiä vastaanottava yritys tarvitsee jatkokehitykseen; ja siirtyykö lisenssi luovutuksessa. Se, ulottuuko GPL erillisiin prosesseihin `hubd` ja `mcpd`, on juristin kysymys, vaikka pistokerajapinta erottaakin ne teknisesti. Vaihtoehto C pysyy avoinna halvimmin, kun hälytys, tietomalli ja käyrät eivät riipu Slintistä.

## Johtopäätökset

Tutkimus kääntää työjärjestyksen. Vaikuttavuus ei synny ensin ulkoasusta, vaan siitä, että laite kestää asioita, jotka demoissa yleensä piilotetaan: anturi irrotetaan, käyttöliittymä tapetaan, tekoälyä pyydetään hiljentämään hälytys, ja joka kerta ruutu kertoo totuuden. Lääkintälaiteinsinööri tunnistaa tämän nopeammin kuin hienon animaation, ja samat kohtaukset ovat valmiiksi testejä.

Työ etenee viidessä portissa: suorituskykykoe ja valinta Slintin ja LVGL:n välillä; ydin, simulaattori ja hälytysmoottori testeineen; käyttöliittymä; tekoälyrajapinta ja taidot; viimeisenä radiomoduulin sovitin. Lisenssipäätös ja hälytysstandardin osto kulkevat rinnalla. Eniten pysyvää arvoa ei ole koodissa vaan vaatimuslistassa ja sen testeissä, koska ne vastaanottaja voi viedä omaan laatujärjestelmäänsä, vaikka jokainen koodirivi kirjoitettaisiin uudelleen.
