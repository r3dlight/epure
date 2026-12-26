# Épure

*[English](README.md) · Français*

Un **nettoyeur de voix en temps réel**, en plugin CLAP et VST3 pour Linux. Six parties, chacune
avec son interrupteur et un seul bouton : le bruit de fond, les clics de bouche, les plosives, les
sifflantes, les respirations et les silences entre les phrases, plus un coupe-bas. L'affichage
montre ce qui sort et, par-dessus, ce qui a été retiré, dans la couleur de la partie qui l'a
retiré.

![L'interface d'Épure](docs/epure.fr.png)

Il se pose sur la piste et travaille pendant la lecture : pas de transfert de la prise vers le
plugin, pas d'analyse préalable. Le prix est un retard fixe de 139 ms à 48 kHz, que l'hôte
compense.

## État du projet

Épure est tout neuf : c'est sa première version, et **elle n'a encore été écoutée par personne**.
Tout ce qui suit a été vérifié par la mesure seulement.

- Par les tests automatiques, sur des signaux construits (voix de synthèse, bruits filtrés) :
  ce que chaque partie retire et ce qu'elle laisse (tableau ci-dessous), la reconstruction exacte
  quand tout est coupé, le retard, le bypass, l'écoute du retiré, l'indépendance à la taille de
  tampon, les deux canaux traités pareillement, le centrage d'une prise d'un seul côté, toutes
  les fréquences d'échantillonnage, les échantillons invalides.
- Sur quatre vraies prises de voix chantée (48 kHz, 24 bits) : les respirations, sifflantes et
  silences trouvés sont plausibles en nombre et en durée. Sur l'une d'elles, mesurée bande par
  bande, les notes ne sont pas touchées (0,0 dB d'écart de 150 Hz à 1,5 kHz sur les passages
  chantés, 0,5 à 0,9 dB au-dessus de 1,5 kHz, où agissent les sifflantes et le bruit). Personne
  n'a vérifié à l'oreille que chaque marque tombe sur le bon son.
- L'interface, sur des captures du binaire autonome, en français et en anglais.
- Le plugin CLAP passe clap-validator (voir [Validation](#validation)), y compris en version de
  débogage, où toute allocation de mémoire pendant le traitement arrête le programme.

| Mesuré sur signaux construits | Réglage | Résultat |
|---|---|---|
| Souffle à −55 dBFS entre deux phrases | Bruit 12 dB | −11,9 dB dans le silence, −7 dB sous la voix, voix à 0,0 dB |
| Ronflette (100 Hz et harmoniques) | Bruit 12 dB | −12,0 dB dans le silence, voix à 0,0 dB |
| Respiration de 300 ms, 30 dB sous la voix | Respirations 12 dB | −11,7 dB ; consonne soufflée de 60 à 120 ms collée à une note : 0,0 dB |
| « s » de 120 ms, 12 dB sous la voix | Sifflantes 6 dB | −5,4 dB sur le « s », voix à 0,0 dB |
| Coup à 60 Hz en début de phrase | Plosives 12 dB | −9,1 dB à 60 Hz, voix à 0,0 dB ; note grave fredonnée à 90 Hz : 0,0 dB |
| Cinq clics de 0,3 ms dans une voyelle | Clics 50 % | cinq trouvés, réparés à −23 dB ; aucun sur une voyelle propre de 90 à 440 Hz |
| Consonne soufflée contre une note, après une respiration | réglages de départ | 0,0 dB ; note qui suit aussitôt une respiration : début à −0,1 dB |
| Prise coupée net dans une note, ou commençant par un « s » | réglages de départ | note à 0,0 dB |
| Prise d'un seul côté, puis un son faible (−45 dBFS) de l'autre côté | Centrer | centrée dès la première note, y compris après cinq minutes de pause ; chacun reprend sa place en moins de 1,5 s |
| Silence bruité entre deux phrases | Silences 20 dB | −20,0 dB ; débuts et fins de phrase à moins de 0,5 dB ; consonne finale 100 à 300 ms après la note : moins de 1,5 dB |
| Lecture lancée au milieu d'une note | réglages de départ | note à 0,0 dB (elle n'est pas prise pour du bruit) |
| Voix craquée, impulsions de 25 à 60 Hz | Clics 50 % | 2 fausses détections au plus, au tout début |

### Ce qu'Épure ne fait pas

- **Enlever la réverbération de la pièce**, ni un bruit qui change sans cesse (circulation,
  conversation derrière). Le bruit doit durer pour être appris.
- **Niveler la voix.** Aucun gain n'est ajouté nulle part : Épure ne fait que retirer.
- **Corriger une prise saturée**, ou reconstruire des aigus ou des graves absents.
- **Éditer à la main** : on ne peut pas reprendre une respiration ou un clic un par un.

## Les sept parties

Dans l'ordre où le son les traverse. Le titre de chaque carte est son interrupteur.

| Partie | Bouton | Ce qu'elle fait |
|---|---|---|
| **Coupe-bas** (hors service au départ) | Fréquence, 20 à 250 Hz | Coupe sous la fréquence choisie, à 12 dB par octave. |
| **Clics** | Sensibilité, 0 à 100 % | Les claquements de langue et de lèvres, jusqu'à 3 ms. Ils sont retrouvés parce que la voix ne peut pas les produire, puis redessinés d'après ce qui les entoure. Trop haut, des attaques de consonnes sont adoucies. |
| **Bruit** | Réduction, 0 à 30 dB | Le spectre du bruit est appris en continu entre les notes. Une bande au niveau du bruit est baissée de la valeur choisie ; une bande qui le dépasse de 9 dB ou plus n'est pas touchée du tout, pour que rien de la voix ne parte avec le bruit. Il faut une pause pour l'apprendre : une seconde environ pour un souffle, trois pour un ronflement. |
| **Plosives** | Réduction, 0 à 24 dB | Quand le bas du spectre (sous 120 Hz) saute au-dessus de son habitude, l'emporte sur le reste et retombe en moins de 80 ms, il est baissé le temps du coup. Une note grave, dont le bas dure, n'est pas touchée. Rien n'est touché au-dessus de 260 Hz. |
| **Sifflantes** | Réduction, 0 à 12 dB | Un son dont le haut (au-dessus de 4 kHz) pèse à peu près autant que le milieu ou davantage (à partir de 6 dB en dessous, pleinement à 4 dB au-dessus). Seul le haut est baissé, progressivement à partir de 3 kHz, d'autant plus que la sifflante est forte par rapport aux notes. |
| **Respirations** | Réduction, 0 à 30 dB | Un son sans hauteur, au moins 12 dB sous les notes fortes, qui n'est pas une sifflante et dure au moins 70 ms. S'il dure moins de 130 ms et qu'une note le suit aussitôt, c'est la consonne de cette note : il n'est pas touché. Baissé, pas coupé. |
| **Silences** (hors service au départ) | Réduction, 0 à 60 dB | Ce qui reste près du bruit de fond, à plus de 120 ms après la dernière note et 60 ms avant la suivante. Ce qui dépasse le bruit de 12 dB (une consonne finale, par exemple) n'en fait pas partie, les respirations non plus : elles gardent leur propre réglage. |

En haut : **Écouter le retiré** fait entendre ce qui est enlevé au lieu de ce qui reste (si on y
reconnaît la voix, c'est trop ; ce que coupe le coupe-bas n'y figure pas, car un filtre décale
aussi les phases et ferait entendre la voix entière) ; **Centrer** rejoue des deux côtés une prise qui n'est que d'un
côté (voir ci-dessous) ; **Bypass** laisse passer le son sans le nettoyer, avec le même retard ;
**Figer** arrête le défilement ; **5 s / 10 s / 20 s** choisit la durée affichée.

### Une prise d'un seul côté

Un micro enregistré sur une entrée d'une paire stéréo donne une piste dont un canal porte la voix
et l'autre rien : elle ne sort que d'une enceinte. Avec **Centrer** (en service au départ), Épure
le remarque et joue le canal qui porte la prise sur les deux sorties, au même niveau, comme le
ferait une piste mono. Une note affichée en bas de l'onde le signale.

- Un canal est tenu pour vide quand il reste 30 dB sous l'autre pendant que celui-ci sonne. La
  décision est prise à l'entrée, en général avant que la première note ne sorte ; si la voix
  dépasse de peu ces 30 dB, le début de la première note peut sortir d'un seul côté. Elle tient
  pendant les pauses, aussi longues soient-elles.
- Quand l'autre canal se met à porter quelque chose (dix fois plus que lorsqu'il était vide, et
  plus que ce que le premier pourrait y laisser fuir), chacun retrouve sa place en une seconde
  et demie au plus, par un fondu de 30 ms. Un son qui resterait plus de 30 dB sous la voix pendant qu'elle
  sonne est tenu pour une fuite et reste recouvert.
- Une prise présente des deux côtés à moins de 30 dB d'écart n'est jamais touchée.
- Le canal qui porte la prise n'est pas modifié, et aucun gain n'est ajouté. La voix sonne plus
  fort simplement parce qu'elle sort des deux enceintes.
- Le Bypass garde le centrage, pour que la comparaison se fasse au même endroit. Pour entendre la
  piste telle qu'elle est, coupez Centrer.

Le mieux reste d'enregistrer en mono : dans Bitwig, choisir l'entrée du micro seule plutôt que la
paire stéréo.

### L'affichage

- En clair, le niveau de ce qui sort, en décibels.
- Par-dessus, en couleur, ce qui a été retiré à cet instant : vert d'eau pour le bruit, rose pour
  un clic, orange pour une plosive, jaune pour une sifflante, violet pour une respiration, gris
  pour un silence. Ce sont les couleurs des cartes.
- Tout en haut, quatre rangées de marques situent les respirations, sifflantes, plosives et clics
  reconnus, qu'ils soient baissés ou non (les clics ne sont cherchés que si leur partie est en
  service).
- Dans chaque carte : la réduction du moment, et le nombre de fois où la partie a trouvé quelque
  chose dans ce qui est affiché.

## Comment ça marche

Le son est découpé en trames de 21 ms qui se recouvrent, une toutes les 5 ms. Chaque trame est
décrite : son niveau, sa périodicité (une note est périodique, un souffle non), la répartition de
son énergie entre le bas, le milieu et le haut. Les trames attendent 90 ms avant de sortir, pour
que la décision prise sur l'une connaisse la suite : un souffle qui dure est une respiration, un
souffle qui devient une note est une consonne. C'est de là que vient l'essentiel du retard.

- **Bruit** : suivi du spectre du bruit par moyenne récursive contrôlée par les minima
  (I. Cohen et B. Berdugo, *Noise estimation by minima controlled recursive averaging for robust
  speech enhancement*, IEEE Signal Processing Letters, 2002), limité ici aux trames sans note pour
  qu'une note tenue ne soit jamais prise pour du bruit ; rapport signal sur bruit de chaque bande
  estimé de façon « dirigée par la décision » (Y. Ephraim et D. Malah, *Speech enhancement using a
  minimum mean-square error short-time spectral amplitude estimator*, IEEE Trans. ASSP, 1984), ce
  qui évite le bruit « musical ». Le gain n'est pas celui de Wiener, qui retire un peu de tout ce
  qui n'est pas très au-dessus du bruit : il vaut la réduction demandée sous −3 dB de rapport
  signal sur bruit, rien du tout au-dessus de +9 dB, et passe en douceur de l'un à l'autre. Sur
  les prises d'essai, ce qui est retiré pendant les notes est ainsi au même niveau que ce qui est
  retiré dans les silences.
- **Clics** : détection par l'erreur d'un prédicteur linéaire et interpolation au sens des
  moindres carrés (S. Godsill et P. Rayner, *Digital Audio Restoration*, Springer, 1998). Une
  voix ajoute une difficulté : le prédicteur se trompe aussi à chaque fermeture des cordes
  vocales. L'erreur est donc comparée à ce qu'atteignent les millisecondes voisines, où ces
  impulsions reviennent et où un clic est seul.
- **Respirations** : les durées retenues viennent de T. Nakano, J. Ogata, M. Goto et Y. Hiraga,
  *Analysis and Automatic Detection of Breath Sounds in Unaccompanied Singing Voice* (ICMPC 2008) :
  1488 respirations chantées, de 50 ms à 1,2 s, avec un pic spectral vers 1,6 à 1,7 kHz. La
  détection elle-même est faite de règles simples, pas du modèle statistique de cet article.
- **Sifflantes, plosives, silences** : règles écrites pour Épure à partir des descripteurs
  ci-dessus.

### Pourquoi pas un réseau de neurones

Les nettoyeurs du commerce en utilisent. Le meilleur modèle libre trouvé, DeepFilterNet 3
(H. Schröter et al., 2023, licence MIT/Apache), a été essayé : il tourne à 2 % d'un cœur, mais il
est entraîné sur de la parole. Sur une prise de voix chantée, il retirait 4 dB en moyenne sur les
notes, et jusqu'à 20 dB sur certaines. Il a été écarté. Les méthodes retenues enlèvent moins de
choses (ni réverbération, ni bruits changeants) mais ne touchent pas aux notes.

## Limites connues

- **Retard** : 6656 échantillons à 48 kHz (139 ms) et 6400 à 44,1 kHz (145 ms) ; le double à
  96 et 88,2 kHz, le quadruple à 192 et 176,4 kHz, soit toujours 139 ou 145 ms. Il ne change
  jamais pendant la lecture. Épure ne convient donc pas au retour casque pendant l'enregistrement.
- **Le bruit est appris à l'écoute**, sur ce qui reste près du niveau le plus calme des dernières
  secondes : un souffle l'est en une seconde de pause environ, un ronflement (périodique comme
  une note) en trois secondes, pendant lesquelles il est affiché comme de la voix. Un bruit qui
  monte d'un coup et reste met une quinzaine de secondes à être repris. Sur une prise sans aucune
  pause, rien n'est appris.
- **Sur les vraies prises d'essai**, pour 12 dB demandés, le dixième le plus calme de la prise
  baisse de 4 à 8 dB : le plancher d'une pièce bouge, et seules les bandes au niveau du bruit
  appris reçoivent toute la réduction.
- **Épure est fait pour une voix seule.** Sur un instrument qui ne s'arrête jamais (une guitare
  d'accompagnement), ses moments les plus calmes sont pris pour le bruit, ses notes graves
  courtes pour des plosives et ses fins de notes pour des respirations : mesuré sur une prise de
  guitare, le retiré arrive par moments à 3 dB du son.
- **Une respiration à peine plus forte que le bruit de fond** (moins de 4 dB au-dessus du bruit
  appris, ou de 6 dB au-dessus du niveau le plus calme) n'est pas reconnue comme telle ; c'est la
  partie Bruit qui la baisse.
- **Une consonne soufflée** (« h », « f » sourd) de plus de 70 ms loin d'une note, ou de plus de
  130 ms collée à une note, peut être prise pour une respiration. Une voix chuchotée aussi.
- **Le début d'une respiration** n'est baissé qu'une fois qu'elle est reconnue : les 50 premières
  millisecondes environ restent telles quelles (avec les Silences en service, elles sont baissées
  comme un silence), et une respiration de moins de 130 ms n'est baissée que sur sa fin. Une
  respiration est relâchée 40 ms avant la note qui la suit, pour que la note commence entière.
- **Plosives** : un coup grave qui dure plus de 80 ms, ou qu'une note grave suit sans que le bas
  retombe, n'est pas baissé. À l'inverse, une syllabe grave très courte (moins de 80 ms, vers
  100 Hz, presque toute dans son fondamental) est prise pour une plosive.
- **Une prise qui commence au milieu d'une note tenue plus de 3 s** sans le moindre silence : la
  note finit par être prise pour un ronflement, jusqu'à la première pause.
- **Un son périodique dans les silences** (retour de casque, instrument voisin) compte comme une
  note : les silences ne se ferment pas dessus.
- **Clics dans une note forte** : ils ne sont repris que s'ils dépassent nettement les impulsions
  de la voix. Ceux qu'on entend sont surtout entre les mots, où ils sont trouvés. Un clic qui en
  suit un autre plus fort à moins de 60 ms peut être manqué : c'est le prix pour ne pas toucher à
  une voix craquée.
- **Stéréo** : les deux canaux reçoivent les mêmes gains, calculés sur leur somme ; seuls les
  clics sont réparés canal par canal. Quand
  l'hôte remet le plugin à zéro (ce qu'il peut faire en relançant la lecture), le centrage d'une
  prise d'un seul côté se décide de nouveau à la première note.
- **Charge processeur** : 1,6 % d'un cœur en stéréo à 48 kHz sur la machine de développement.

## Installation

Il faut Rust (1.88 ou plus récent) et, sous Linux, les paquets de développement de X11, XCB,
OpenGL, ALSA et JACK.

```sh
cargo xtask bundle epure --release
cp packaging/install.sh target/bundled/
target/bundled/install.sh          # le plugin CLAP, dans ~/.clap
target/bundled/install.sh vst3     # ou le plugin VST3, dans ~/.vst3
```

N'installez qu'un des deux formats, sinon l'hôte listera le plugin deux fois.

Pour regarder l'interface sans hôte, avec une prise fabriquée qui passe en boucle :

```sh
EPURE_DEMO=1 cargo run --release -- --backend dummy
EPURE_TAKE=ma-prise.wav cargo run --release -- --backend dummy   # ou une vraie prise à 48 kHz
```

Pour nettoyer un fichier et lire ce qui a été trouvé :

```sh
cargo run --release --example render -- prise.wav propre.wav breath=12 gap=20 verbose=1
```

## Validation

```sh
cargo test --lib
clap-validator validate target/bundled/Epure.clap --only-failed \
  --exclude 'state-(invalid-random|reproducibility)'
```

Deux familles de tests de clap-validator sont écartées, pour des raisons qui tiennent à nih-plug
et non à Épure : `state-invalid-random` (nih-plug alloue la longueur qu'annonce un état abîmé) et
`state-reproducibility-*` (le validateur attend depuis juillet 2026 un nouveau parcours des
paramètres après le chargement d'un état, que nih-plug ne demande pas).

## Intégration continue

`.github/workflows/ci.yml` s'exécute à chaque push et à chaque pull request. Sous Linux x86-64 il
vérifie la mise en forme et les avertissements, lance les tests, crée les plugins, valide la version
CLAP avec clap-validator et met à disposition une archive contenant les deux plugins, le script
d'installation, la licence et les README. Sous Windows x86-64 il lance les tests, crée les plugins, les valide et met à disposition une
archive zip, qui contient `install.bat` : un double-clic copie le plugin CLAP dans
`%LOCALAPPDATA%\Programs\Common\CLAP`, le dossier de l'utilisateur courant, sans droits
d'administrateur (`install.bat vst3` pour le plugin VST3, `install.bat uninstall` pour retirer les
deux). **Personne n'a lancé la version Windows dans un hôte, et ce script n'a jamais été exécuté
sur une machine Windows.** Pousser une étiquette comme `v0.1.0`,
qui doit correspondre à la version de `Cargo.toml`, publie en plus une version avec ces archives et
leurs sommes de contrôle. C'est la version Linux qui décide : si Windows échoue, la version sort
sans son archive. macOS n'est pas compilé.

## À faire

- Écouter : c'est la première chose, sur des voix chantées et parlées.
- Affiner les seuils de détection d'après cette écoute.
- Un manuel, comme celui de Relief.

## Licence

GPL-3.0-or-later. Épure est construit avec [nih-plug](https://github.com/robbert-vdh/nih-plug)
(ISC), [egui](https://github.com/emilk/egui) (MIT/Apache-2.0) et
[RealFFT](https://github.com/HEnquist/realfft) (MIT).
