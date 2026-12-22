# Test data

Real posters and titles for tests and for the fake KinoPub server
(`scenarios/fake_kinopub.py`), which serves them with made-up quality,
ratings and episodes, so the scenarios run on a computer without an
account. Stage 1 drew the screens from this data; since stage 2 the app
shows KinoPub, and the package no longer carries it.

- `catalog.tsv` — poster file, year and title of each film.
- `posters/` — the posters, cropped to 2:3 and scaled to 270×405 JPEG (about
  the size KinoPub serves).
- `faces/` — portraits of nobody, drawn by a program, near and far, low and to
  the side, as photos are: for the circles of directors and actors.

## Posters

All are public domain in the United States (published without a copyright
notice or not renewed) according to Wikimedia Commons; each file page gives
the reason. Only the crop and the size were changed. Posters of animated
characters, posters marked as trademarked and posters built around a
photograph of an actor were left out.

| File | Source |
|---|---|
| `posters/bucket-of-blood.jpg` | [File:A_Bucket_of_Blood_(1959_film_poster).png](https://commons.wikimedia.org/wiki/File:A_Bucket_of_Blood_(1959_film_poster).png) |
| `posters/anatomy-of-a-murder.jpg` | [File:AnatomyMurder2.jpg](https://commons.wikimedia.org/wiki/File:AnatomyMurder2.jpg) |
| `posters/atomic-submarine.jpg` | [File:Atomic_submarineposter.jpg](https://commons.wikimedia.org/wiki/File:Atomic_submarineposter.jpg) |
| `posters/attack-of-the-puppet-people.jpg` | [File:Attack_of_the_Puppet_People_Poster.jpg](https://commons.wikimedia.org/wiki/File:Attack_of_the_Puppet_People_Poster.jpg) |
| `posters/beginning-of-the-end.jpg` | [File:Beginningoftheend.jpg](https://commons.wikimedia.org/wiki/File:Beginningoftheend.jpg) |
| `posters/carnival-of-souls.jpg` | [File:Carnival_of_Souls_(1962_one-sheet_poster).jpg](https://commons.wikimedia.org/wiki/File:Carnival_of_Souls_(1962_one-sheet_poster).jpg) |
| `posters/day-of-the-triffids.jpg` | [File:Day_of_the_triffids_poster.jpg](https://commons.wikimedia.org/wiki/File:Day_of_the_triffids_poster.jpg) |
| `posters/deadly-mantis.jpg` | [File:Deadlymantis.JPG](https://commons.wikimedia.org/wiki/File:Deadlymantis.JPG) |
| `posters/fabulous-world-of-jules-verne.jpg` | [File:Fabworldofjulesverne.jpg](https://commons.wikimedia.org/wiki/File:Fabworldofjulesverne.jpg) |
| `posters/fighting-devil-dogs.jpg` | [File:Fightingdevildogs.jpg](https://commons.wikimedia.org/wiki/File:Fightingdevildogs.jpg) |
| `posters/forbidden-planet.jpg` | [File:Forbiddenplanetposter.jpg](https://commons.wikimedia.org/wiki/File:Forbiddenplanetposter.jpg) |
| `posters/giant-gila-monster.jpg` | [File:Giant_Gila_Monster_poster.jpg](https://commons.wikimedia.org/wiki/File:Giant_Gila_Monster_poster.jpg) |
| `posters/house-on-haunted-hill.jpg` | [File:House_on_Haunted_Hill.jpg](https://commons.wikimedia.org/wiki/File:House_on_Haunted_Hill.jpg) |
| `posters/teenage-werewolf.jpg` | [File:I_Was_A_Teenage_Werewolf-poster.jpg](https://commons.wikimedia.org/wiki/File:I_Was_A_Teenage_Werewolf-poster.jpg) |
| `posters/incredible-shrinking-man.jpg` | [File:IncredibleShrinkingMan-poster.jpg](https://commons.wikimedia.org/wiki/File:IncredibleShrinkingMan-poster.jpg) |
| `posters/invasion-of-the-body-snatchers.jpg` | [File:Invasion_of_the_Body_Snatchers_(1956_poster).jpg](https://commons.wikimedia.org/wiki/File:Invasion_of_the_Body_Snatchers_(1956_poster).jpg) |
| `posters/jason-and-the-argonauts.jpg` | [File:Jason_and_the_argounauts.jpg](https://commons.wikimedia.org/wiki/File:Jason_and_the_argounauts.jpg) |
| `posters/king-dinosaur.jpg` | [File:King_Dinosaur.jpg](https://commons.wikimedia.org/wiki/File:King_Dinosaur.jpg) |
| `posters/lost-planet-airmen.jpg` | [File:Lost_Planet_Airmen_FilmPoster.jpeg](https://commons.wikimedia.org/wiki/File:Lost_Planet_Airmen_FilmPoster.jpeg) |
| `posters/masked-marvel.jpg` | [File:Masked_Marvel_poster.jpg](https://commons.wikimedia.org/wiki/File:Masked_Marvel_poster.jpg) |
| `posters/monster-on-the-campus.jpg` | [File:Monsteronthecampus.jpg](https://commons.wikimedia.org/wiki/File:Monsteronthecampus.jpg) |
| `posters/night-tide.jpg` | [File:Night_Tide,_film_poster.jpg](https://commons.wikimedia.org/wiki/File:Night_Tide,_film_poster.jpg) |
| `posters/plan-9-from-outer-space.jpg` | [File:Plan_9_Alternative_poster.jpg](https://commons.wikimedia.org/wiki/File:Plan_9_Alternative_poster.jpg) |
| `posters/time-machine.jpg` | [File:Poster_for_the_1960_film_The_Time_Machine_(2).jpg](https://commons.wikimedia.org/wiki/File:Poster_for_the_1960_film_The_Time_Machine_(2).jpg) |
| `posters/reptilicus.jpg` | [File:REPTILICUS_(3).JPG](https://commons.wikimedia.org/wiki/File:REPTILICUS_(3).JPG) |
| `posters/radar-men-from-the-moon.jpg` | [File:Radarmen2.jpg](https://commons.wikimedia.org/wiki/File:Radarmen2.jpg) |
| `posters/robot-monster.jpg` | [File:Robot_Monster.jpg](https://commons.wikimedia.org/wiki/File:Robot_Monster.jpg) |
| `posters/silent-enemy.jpg` | [File:Silenpos.jpg](https://commons.wikimedia.org/wiki/File:Silenpos.jpg) |
| `posters/tarantula.jpg` | [File:Tarantula_1955.jpg](https://commons.wikimedia.org/wiki/File:Tarantula_1955.jpg) |
| `posters/target-earth.jpg` | [File:Target_Earth_poster_1954.jpg](https://commons.wikimedia.org/wiki/File:Target_Earth_poster_1954.jpg) |
| `posters/teenagers-from-outer-space.jpg` | [File:Teenagersouterspace.jpg](https://commons.wikimedia.org/wiki/File:Teenagersouterspace.jpg) |
| `posters/7th-voyage-of-sinbad.jpg` | [File:The_7th_Voyage_of_Sinbad_(1958_poster).jpeg](https://commons.wikimedia.org/wiki/File:The_7th_Voyage_of_Sinbad_(1958_poster).jpeg) |
| `posters/creation-of-the-humanoids.jpg` | [File:The_Creation_of_the_Humanoids_FilmPoster.jpeg](https://commons.wikimedia.org/wiki/File:The_Creation_of_the_Humanoids_FilmPoster.jpeg) |
| `posters/day-the-earth-stood-still.jpg` | [File:The_Day_the_Earth_Stood_Still_(1951_poster).jpeg](https://commons.wikimedia.org/wiki/File:The_Day_the_Earth_Stood_Still_(1951_poster).jpeg) |
| `posters/magnificent-seven.jpg` | [File:The_Magnificent_Seven_(1960_limited_ed_Saul_Bass_poster).jpg](https://commons.wikimedia.org/wiki/File:The_Magnificent_Seven_(1960_limited_ed_Saul_Bass_poster).jpg) |
| `posters/monolith-monsters.jpg` | [File:The_Monolith_Monsters.jpg](https://commons.wikimedia.org/wiki/File:The_Monolith_Monsters.jpg) |
| `posters/thing-from-another-world.jpg` | [File:The_Thing_From_Another_World_(1951_poster).jpg](https://commons.wikimedia.org/wiki/File:The_Thing_From_Another_World_(1951_poster).jpg) |
| `posters/war-of-the-worlds.jpg` | [File:The_War_of_the_Worlds_(1953_film_poster).jpg](https://commons.wikimedia.org/wiki/File:The_War_of_the_Worlds_(1953_film_poster).jpg) |
| `posters/land-unknown.jpg` | [File:Thelandunknownposter.jpg](https://commons.wikimedia.org/wiki/File:Thelandunknownposter.jpg) |
| `posters/tobor-the-great.jpg` | [File:Tobor_the_Great_poster.jpg](https://commons.wikimedia.org/wiki/File:Tobor_the_Great_poster.jpg) |
| `posters/vertigo.jpg` | [File:Vertigomovie_restoration.jpg](https://commons.wikimedia.org/wiki/File:Vertigomovie_restoration.jpg) |
| `posters/west-side-story.jpg` | [File:West_Side_Story_1961_film_poster.jpg](https://commons.wikimedia.org/wiki/File:West_Side_Story_1961_film_poster.jpg) |
| `posters/world-without-end.jpg` | [File:Worldwithoutend.jpg](https://commons.wikimedia.org/wiki/File:Worldwithoutend.jpg) |
| `posters/zombies-of-the-stratosphere.jpg` | [File:Zombies_of_the_Stratosphere_poster.jpg](https://commons.wikimedia.org/wiki/File:Zombies_of_the_Stratosphere_poster.jpg) |
