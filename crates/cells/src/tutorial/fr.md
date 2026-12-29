# Découvrir les notebooks

Ce notebook est un programme C découpé en petits morceaux, appelés **cellules**. Vous les exécutez une par une et voyez chaque résultat juste sous son code. Des notes comme celle-ci peuvent s’intercaler. Vous pouvez aussi créer des notebooks en C++.

Cliquez sur la cellule ci-dessous et appuyez sur **{cell}**, ou cliquez sur son bouton ▶.

@

## 1. Une cellule est l’intérieur de main

Cette cellule est exactement la même chose que ce programme complet :

@

Clover Notebook écrit `main` et inclut `stdio.h` pour vous. Tout ce que vous pouvez écrire dans `main` fonctionne dans une cellule, comme les variables, les conditions et les boucles :

@

Changez le `7` et exécutez de nouveau la cellule. Son résultat est remplacé.

## 2. Les cellules partagent leurs variables

Exécutez ces deux cellules dans l’ordre. La deuxième utilise la variable de la première.

@

@

Ensemble, elles reviennent à écrire l’une après l’autre dans `main` :

@

Exécutez maintenant de nouveau la deuxième cellule seulement. Vous obtenez 7 pommes, car un notebook retient ses variables entre les exécutions. Le nombre entre crochets à côté d’une cellule indique quand elle a été exécutée : `[4]` était la quatrième.

**Redémarrer**, en haut, oublie toutes les variables pour que vous puissiez repartir de zéro.

## 3. Les fonctions vont dans une cellule Déclarations

En C, une fonction ne peut pas être écrite à l’intérieur de `main`, elle ne peut donc pas non plus être dans une cellule normale. Placez les fonctions, les types et les macros dans une cellule **Déclarations**. C’est la partie du fichier au-dessus de `main`.

@

Exécutez-la une fois. Elle n’affiche rien, mais les cellules suivantes peuvent maintenant utiliser `Book` et `pages_left` :

@

En un seul programme :

@

Pour ajouter une cellule, utilisez **Code**, **Markdown** et **Déclarations** en haut, ou passez la souris entre deux cellules.

## 4. Inclure ce qu’il vous faut

Écrivez un `#include` dans la cellule qui en a besoin. Clover Notebook le déplace en haut du programme. La bibliothèque standard est prête à l’emploi. Les autres, comme raylib, s’installent d’un clic dans le panneau **Bibliothèques**.

@

## 5. Demander une saisie

`scanf` fonctionne comme dans tout programme C. Exécutez la cellule, tapez votre réponse en dessous et appuyez sur **Entrée**.

@

## 6. Les erreurs sont sans danger

Supprimez un point-virgule dans une cellule ci-dessus et exécutez-la. Clover Notebook montre l’erreur sur sa ligne, et vos variables gardent leurs valeurs. Corrigez la ligne et exécutez de nouveau la cellule.

## 7. Un notebook complet

Voici comment tout s’assemble : un petit rapport sur une semaine de températures. D’abord les fonctions :

@

Puis les données, dans une cellule à part pour les modifier facilement :

@

Chaque question a maintenant sa propre cellule :

@

@

Un résultat n’est pas forcément du texte. Avec `plot.h` de Clover Notebook, les mêmes nombres deviennent un graphique :

@

Changez une température, exécutez de nouveau la cellule des données, puis les cellules en dessous.

## Pour aller plus loin

- **{run}** exécute tout le notebook depuis le début. Faites-le avant de le partager, pour vérifier qu’il fonctionne en repartant de zéro.
- Ce notebook est en mode **Libre** : exécutez n’importe quelle cellule, dans n’importe quel ordre. En mode **De haut en bas**, chaque exécution repart de la première cellule. Choisissez le mode en haut à droite.
- Quand votre code s’étend sur plusieurs fichiers, utilisez des fichiers `.c` et `.h` ordinaires. Un notebook peut aussi inclure vos en-têtes. **Enregistrer en fichier source**, dans le menu Notebook, transforme un notebook en fichier de ce type.
- **Exporter en page web** et **Imprimer ou enregistrer en PDF**, dans le menu Fichier, servent à le partager.

Ce notebook est à vous, changez-y ce que vous voulez, et enregistrez-le avec **{save}** pour le garder. La page d’accueil et le menu Aide en ouvrent toujours une nouvelle copie.
