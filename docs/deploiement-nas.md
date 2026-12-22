# Déployer l'API sur le NAS

L'API tourne dans un conteneur Docker. La base n'est pas dans l'image : tu la copies à la main dans un dossier du NAS, que le conteneur lit en lecture seule. Le NAS s'occupe du HTTPS et transmet les requêtes à l'API.

```
Internet ──HTTPS──▶ reverse proxy du NAS ──HTTP──▶ 127.0.0.1:8080 ──▶ conteneur popote
                                                                         │ lecture seule
                                                              dossier popote/data/popote.db
```

Besoins : Docker et Docker Compose sur le NAS, un accès SSH (ou l'explorateur de fichiers du NAS), et un nom de domaine qui pointe vers ta box.

## 1. Préparer la base sur le Mac

```bash
popote export --out popote.db
```

C'est ce fichier qu'il faut copier, **pas** `data/popote.db` : l'API refuse la base de travail. L'export contient seulement les règles de remplacement validées et ne pèse que quelques Mo (environ 5 Ko par recette).

## 2. Installer le conteneur (une seule fois)

Sur le NAS, crée un dossier, par exemple `/volume1/docker/popote`, avec un sous-dossier `data` :

```
popote/
├── compose.yaml      ← copie de deploy/compose.yaml
└── data/
    └── popote.db
```

Copie la base, puis lance :

```bash
cd /volume1/docker/popote
chmod 644 data/popote.db       # l'API tourne sans droits : le fichier doit être lisible par tous
docker compose up -d
curl http://127.0.0.1:8080/v1/stats
```

L'application web est servie à la racine : `http://127.0.0.1:8080/` sur le NAS, puis `https://popote.ton-domaine.fr/` une fois le proxy en place.

Le conteneur monte le **dossier** `data`, pas le fichier. C'est ce qui permet de remplacer la base sans redémarrer.

Si l'image est privée sur GitHub, rends-la publique une fois (GitHub → ton profil → Packages → `popote-api` → Package settings → Change visibility), ou connecte le NAS avec `docker login ghcr.io`.

## 3. Le reverse proxy du NAS

Crée une règle qui envoie `https://popote.ton-domaine.fr` vers `http://127.0.0.1:8080`. Sur un Synology : Panneau de configuration → Portail de connexion → Avancé → Proxy inversé. Sur un QNAP : Network & Virtual Switch → Reverse Proxy.

**Important** : le proxy doit transmettre l'adresse du visiteur dans l'en-tête `X-Forwarded-For`. Sinon l'API voit toutes les requêtes venir du NAS, et tous les visiteurs partagent la même limite de requêtes. Le proxy de Synology le fait par défaut. Pour vérifier, regarde les journaux du conteneur après deux requêtes depuis deux réseaux différents (Wi-Fi et 4G), ou fais 60 lancers de dé de suite depuis ton téléphone : seul ton téléphone doit recevoir des erreurs 429.

L'API ne croit cet en-tête que s'il vient d'un réseau privé (`POPOTE_TRUSTED_PROXIES`). Le port 8080 n'écoute que sur `127.0.0.1` : depuis Internet, on ne peut passer que par le proxy. N'ouvre pas le port 8080 sur ta box.

## 4. Mettre la base à jour

Ne jamais écraser `popote.db` pendant qu'elle est servie. Copie la nouvelle sous un autre nom **dans le même dossier**, puis renomme-la :

```bash
scp popote.db nas:/volume1/docker/popote/data/popote.db.new
ssh nas 'cd /volume1/docker/popote/data && chmod 644 popote.db.new && mv popote.db.new popote.db'
```

L'API voit le nouveau fichier en 5 à 10 secondes et le charge sans couper les requêtes en cours. Si le fichier est invalide (copie incomplète, mauvaise base), elle le signale dans ses journaux et continue de servir l'ancienne. Pour contrôler : `curl https://popote.ton-domaine.fr/v1/stats` donne la date d'export.

## 5. Mettre l'image à jour, revenir en arrière

Chaque fusion sur `main` publie `ghcr.io/guillaumeescande/popote-api:latest`, ainsi qu'une étiquette par commit (`sha-1a2b3c4`) et par version (`0.2.0` pour une étiquette git `v0.2.0`).

```bash
docker compose pull && docker compose up -d     # mise à jour
```

Pour revenir en arrière, remplace `latest` par l'étiquette précédente dans `compose.yaml`, puis relance `docker compose up -d`. La base n'est pas touchée.

## 6. Réglages

Toutes les options sont des variables d'environnement, dans `compose.yaml` (voir la liste dans le [README](../README.md#5-service-2--api-web)). Les plus utiles :

- `POPOTE_RATE_PER_MINUTE` et `POPOTE_RATE_BURST` : limite par visiteur. Par défaut, environ 120 recherches ou 48 lancers de dé par minute.
- `POPOTE_WORKERS` : requêtes traitées en même temps. 4 suffit pour un NAS à 2 cœurs.
- `mem_limit` : 256 Mo laissent une large marge. L'API utilise environ 15 Mo au repos et une centaine de Mo sous forte charge avec un million de recettes.

## Dépannage

| Symptôme | Cause probable |
|---|---|
| « NanoCPUs can not be set » au démarrage | Le Docker du NAS ne gère pas la limite de processeur : retirer `cpus` de `compose.yaml` |
| « Your kernel does not support memory limit » | Même chose pour la mémoire : retirer `mem_limit` |
| `/healthz` renvoie 503, conteneur `unhealthy` | Pas de `data/popote.db`, ou fichier refusé : lire `docker logs popote` |
| « base de travail, pas un export » dans les journaux | Tu as copié `data/popote.db` du Mac au lieu d'un `popote export` |
| « unable to open database » | Fichier non lisible : `chmod 644 data/popote.db` |
| La nouvelle base n'est pas prise en compte | Le fichier a été monté seul au lieu du dossier, ou écrasé au lieu d'être renommé |
| Des visiteurs reçoivent des erreurs 429 sans raison | Le proxy ne transmet pas `X-Forwarded-For` (voir §3) |

Une vraie attaque DDoS sature la connexion Internet avant d'atteindre l'API : seul un service placé devant (Cloudflare, par exemple) peut l'absorber.
