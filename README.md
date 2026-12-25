# AxelouDownloader

Télécharge une vidéo ou une musique en MP4, MP3 ou WAV, de 360p à 4K. Application Windows en un seul fichier, au style pixel.

Site : https://dl.axelou.dev

## Télécharger

Prends `AxelouDownloader.exe` dans la dernière [Release](https://github.com/axelou017/AxelouDownloader/releases/latest). L'app se met à jour toute seule depuis les Releases (désactivable dans les paramètres).

## Fonctions

- YouTube, Spotify et la plupart des sites vidéo
- Qualité de 360p à 4K, upscale IA en local avec 4 modèles au choix (rapide vidéo, réaliste, anime, Real-CUGAN), ou en ligne avec une clé Replicate ou Magic Hour
- Plusieurs téléchargements en même temps, dans une liste où tu peux en ajouter à tout moment
- Onglet UPSCALER : glisse tes propres vidéos pour les agrandir par IA, son compris
- Poids maximum : le fichier est compressé pour tenir dans la taille choisie
- Nom des fichiers avec variables : `{titre}`, `{chaine}`, `{date}`, `{qualite}`, `{format}`, `{id}`
- Extension navigateur : un clic envoie la page ouverte à l'app

## Compiler

```
cargo build --release
```
