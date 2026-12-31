#!/usr/bin/env python3
"""Finds the mouth shapes of the Choir (src/devices/choir/vowels.rs).

For each kind of voice and vowel it searches for the mouth whose tube rings
at the resonances measured on singers, and prints the rows of the table in
vowels.rs. Run it again after a change to the tube (src/devices/choir/
tube.rs), whose constants and area function are repeated here; the tests in
vowels.rs then say whether the new shapes hold. Needs numpy. Takes a few
minutes.

A tube of n sections is a linear system of 2n + 1 numbers (the wave up and
the wave down in each section, and the state of the lips), so its
resonances are the eigenvalues of the matrix that takes one step: no audio
is rendered. The search (Nelder-Mead) minimises the distance in pitch of
the three lowest resonances from the measured ones at 44.1, 48 and 96 kHz
together, because the number of sections changes with the rate, and stays
near the shape it starts from. Tenors start from a rough guess per vowel;
basses and altos from the tenors' shape and sopranos from the altos', so
that neighbouring voices get like shapes that can be blended.

Five vowels were measured on singers. The other vowels of speech are placed
among them (RAISED, BLENDS, ROUNDED): each has resonances part of the way
from one measured vowel to another, or is one of them with rounded lips,
with two helper points that are no vowel of the table themselves. Their
mouths are searched for like the measured ones. A tenor's starts from the
same blend of the mouths it lies between. Every other voice tries two
starts, its neighbour's mouth and its own blend, and keeps the one that
rings truer and stays nearer its neighbour.

The table goes to standard output, as it stands in vowels.rs. What each
mouth rings at goes to standard error.
"""

import sys

import numpy as np

SOUND_SPEED = 35000.0
VOICE_BOX_RETURN = 0.94
WALL_LOSS_HZ = 20.0
VOICE_BOX_CM, VOICE_BOX_AREA, LIPS_CM = 2.2, 0.5, 1.0
TONGUE_REACH = 0.22
MEASURES = 4
NARROWEST = 0.02

# (first, second, third resonance) in Hz: the formant table in the Csound
# manual.
MEASURED = {
    "Bass": {"oo": (350, 600, 2400), "oh": (400, 750, 2400), "ah": (600, 1040, 2250),
             "eh": (400, 1620, 2400), "ee": (250, 1750, 2600)},
    "Tenor": {"oo": (350, 600, 2700), "oh": (400, 800, 2600), "ah": (650, 1080, 2650),
              "eh": (400, 1700, 2600), "ee": (290, 1870, 2800)},
    "Alto": {"oo": (325, 700, 2530), "oh": (450, 800, 2830), "ah": (800, 1150, 2800),
             "eh": (400, 1600, 2700), "ee": (350, 1700, 2700)},
    "Soprano": {"oo": (325, 700, 2700), "oh": (450, 800, 2830), "ah": (800, 1150, 2900),
                "eh": (350, 2000, 2800), "ee": (270, 2140, 2950)},
}
# The other vowels, by where they lie among the measured ones: blends are
# (vowel, vowel, how far from the first to the second), in pitch.
#
# "front" is the open front corner of the vowel space, which the measured
# five lack (their "ah" is the Italian one, in the middle): "ah" with its
# second resonance raised as far as from "ɑ" toward "a" in speech.
# "middle" is the middle of the vowel space, where the mouth is at rest:
# half way from "eh" to "ah". Rounding the lips lowers the upper resonances
# and leaves the first.
RAISED = {"front": ("ah", (1.05, 1.35, 1.0))}
ROUNDED = {"y": ("ee", (1.0, 0.85, 0.85)), "ø": ("eh", (1.0, 0.85, 0.9))}
# How far is one number, or one for each of the three resonances: ʊ is said
# with the tongue well toward the middle, which raises its second
# resonance above that of both "oo" and "oh".
BLENDS = {"middle": ("eh", "ah", 0.5), "ɪ": ("ee", "eh", 0.5), "ɛ": ("eh", "front", 0.45), "æ": ("eh", "front", 0.75),
          "a": ("front", "front", 0.0), "ɜ": ("middle", "front", 0.35), "ʌ": ("ah", "middle", 0.5),
          "ə": ("middle", "middle", 0.0), "ɔ": ("oh", "ah", 0.5), "ʊ": ("oo", "middle", (0.25, 0.45, 0.25))}
# The rows of the table in vowels.rs: the vowels of lyrics.rs, in its order.
ROWS = {"i": "ee", "ɪ": None, "y": None, "e": "eh", "ɛ": None, "ø": None, "æ": None, "a": None,
        "ə": None, "ɜ": None, "ʌ": None, "ɑ": "ah", "ɔ": None, "o": "oh", "ʊ": None, "u": "oo"}

LENGTH_CM = {"Bass": 18.2, "Tenor": 17.2, "Alto": 15.4, "Soprano": 14.6}

# A mouth is (tongue, gap, throat, front, lips), as in vowels.rs.
LOWEST = np.array([0.2, 0.08, 0.4, 0.4, 0.15])
HIGHEST = np.array([0.85, 6.0, 9.0, 9.0, 7.0])
GUESS = {"oo": (0.5, 0.3, 4, 4, 0.35), "oh": (0.42, 0.5, 3, 6, 0.8), "ah": (0.33, 0.4, 1.3, 7, 4),
         "eh": (0.68, 1.3, 5, 3.5, 2.5), "ee": (0.76, 0.3, 6, 2.2, 1.8)}
RATES = ((0.5, 44100), (1.0, 48000), (0.5, 96000))


def areas(mouth, length, rate):
    tongue, gap, throat, front, lips = mouth
    n = max(4, int(round(length * rate / SOUND_SPEED)))
    x = (np.arange(n * MEASURES) + 0.5) / (n * MEASURES)
    t = np.clip((x - tongue) / TONGUE_REACH, -1, 1)
    opened = throat + (front - throat) * (0.5 + 0.5 * np.sin(np.pi * t / 2))
    area = opened - (opened - gap) * 0.5 * (1 + np.cos(np.pi * t))
    area = np.where(x * length < VOICE_BOX_CM, VOICE_BOX_AREA, area)
    area = np.where((1 - x) * length < LIPS_CM, lips, area)
    return np.maximum(area.reshape(n, MEASURES).mean(axis=1), NARROWEST)


def resonances(mouth, length, rate):
    """Frequencies of the tube's resonances, lowest first."""
    area, lips = areas(mouth, length, rate), mouth[4]
    n = len(area)
    wall = np.exp(-np.pi * WALL_LOSS_HZ / rate)
    turn = np.zeros(n)
    turn[1:] = (area[:-1] - area[1:]) / (area[:-1] + area[1:])
    lip_return = 0.98 - 0.18 * min(lips / 5.0, 1.0)
    leaves_hz = min(1.5 * SOUND_SPEED / (2 * np.pi * np.sqrt(lips / np.pi)), 0.45 * rate)
    lip_coef = 1 - np.exp(-2 * np.pi * leaves_hz / rate)
    # Rows and columns: up[0..n], down[0..n], the lips.
    step = np.zeros((2 * n + 1, 2 * n + 1))
    for i in range(n):
        if i == 0:
            step[0, n] = wall * VOICE_BOX_RETURN
        else:
            step[i, i - 1] = wall * (1 - turn[i])
            step[i, n + i] = -wall * turn[i]
        if i == n - 1:
            step[n + i, 2 * n] = -wall * lip_return
        else:
            step[n + i, n + i + 1] = wall * (1 + turn[i + 1])
            step[n + i, i] = wall * turn[i + 1]
    step[2 * n, 2 * n] = 1 - lip_coef
    step[2 * n, n - 1] = lip_coef
    values = np.linalg.eigvals(step)
    values = values[values.imag > 1e-6]
    return np.sort(np.angle(values) * rate / (2 * np.pi))


def distance(mouth, measured, length, rate):
    found = resonances(mouth, length, rate)
    if len(found) < 3:
        return 9.0
    return sum(w * np.log(f / m) ** 2 for w, f, m in zip((1, 1, 0.4), found, measured))


def search(cost, start, rounds=500):
    """Nelder-Mead from `start`."""
    points = [np.array(start, float)]
    for i in range(len(start)):
        point = np.array(start, float)
        point[i] *= 1.2
        points.append(point)
    costs = [cost(p) for p in points]
    for _ in range(rounds):
        order = np.argsort(costs)
        points = [points[i] for i in order]
        costs = [costs[i] for i in order]
        centre = np.mean(points[:-1], axis=0)
        mirrored = centre + (centre - points[-1])
        mirrored_cost = cost(mirrored)
        if mirrored_cost < costs[0]:
            further = centre + 2 * (centre - points[-1])
            further_cost = cost(further)
            points[-1], costs[-1] = (
                (further, further_cost) if further_cost < mirrored_cost else (mirrored, mirrored_cost)
            )
        elif mirrored_cost < costs[-2]:
            points[-1], costs[-1] = mirrored, mirrored_cost
        else:
            nearer = centre + 0.5 * (points[-1] - centre)
            nearer_cost = cost(nearer)
            if nearer_cost < costs[-1]:
                points[-1], costs[-1] = nearer, nearer_cost
            else:
                points = [points[0]] + [points[0] + 0.5 * (p - points[0]) for p in points[1:]]
                costs = [costs[0]] + [cost(p) for p in points[1:]]
    return np.clip(points[int(np.argmin(costs))], LOWEST, HIGHEST)


def placed(section, known):
    """Resonances and a first mouth for every vowel that was not measured.

    `known` has the mouths of the measured vowels of this section.
    """
    rings = dict(MEASURED[section])
    mouths = dict(known)
    for name, (vowel, ratios) in RAISED.items():
        rings[name] = tuple(f * r for f, r in zip(rings[vowel], ratios))
        mouths[name] = np.array(known[vowel]) * (1, 1, 1.5, 1, 1)
    # A blend may be placed from an earlier one, so they go as written.
    for name, (a, b, t) in BLENDS.items():
        far = np.broadcast_to(t, 3)
        rings[name] = tuple(fa * (fb / fa) ** t for fa, fb, t in zip(rings[a], rings[b], far))
        t = float(np.mean(far))
        mouths[name] = np.exp((1 - t) * np.log(mouths[a]) + t * np.log(mouths[b]))
    for name, (vowel, ratios) in ROUNDED.items():
        rings[name] = tuple(f * r for f, r in zip(rings[vowel], ratios))
        mouths[name] = np.array(known[vowel]) * (1, 1, 1, 1, 0.5)
    wanted = [name for name, measured in ROWS.items() if measured is None]
    return {name: rings[name] for name in wanted}, {name: mouths[name] for name in wanted}


def off(mouth, measured, section):
    """How far a mouth rings from `measured`, over the rates."""
    return sum(w * distance(mouth, measured, LENGTH_CM[section], r) for w, r in RATES)


def apart(mouth, other):
    """How unlike two mouths are."""
    return np.sum(np.log(np.asarray(mouth, float) / np.asarray(other, float)) ** 2)


def fit(section, starts, stay_near, rings=None):
    shapes = {}
    for vowel, measured in (rings or MEASURED[section]).items():
        start = np.array(starts[vowel], float)

        def cost(mouth):
            mouth = np.clip(mouth, LOWEST, HIGHEST)
            return off(mouth, measured, section) + stay_near * apart(mouth, start)

        shapes[vowel] = np.round(search(cost, start), 3)
    return shapes


def fit_placed(section, rings, neighbour, blended):
    """The mouths of the placed vowels of a voice that has a neighbour."""
    tries = (fit(section, neighbour, 0.01, rings), fit(section, blended, 0.01, rings))

    def score(mouth, vowel):
        on_a_bound = np.any(mouth <= LOWEST) or np.any(mouth >= HIGHEST)
        return off(mouth, rings[vowel], section) + 0.01 * apart(mouth, neighbour[vowel]) + on_a_bound

    return {vowel: min((t[vowel] for t in tries), key=lambda mouth: score(mouth, vowel)) for vowel in rings}


def main():
    measured = {"Tenor": fit("Tenor", GUESS, 0.002)}
    measured["Alto"] = fit("Alto", measured["Tenor"], 0.01)
    measured["Bass"] = fit("Bass", measured["Tenor"], 0.01)
    measured["Soprano"] = fit("Soprano", measured["Alto"], 0.01)
    # The placed vowels go the same way: tenors from the blend of the
    # mouths they lie between, every other voice from its neighbour.
    others, rings_of = {}, {}
    for section, neighbour in (("Tenor", None), ("Alto", "Tenor"), ("Bass", "Tenor"), ("Soprano", "Alto")):
        rings_of[section], blended = placed(section, measured[section])
        if neighbour is None:
            others[section] = fit(section, blended, 0.002, rings_of[section])
        else:
            others[section] = fit_placed(section, rings_of[section], others[neighbour], blended)
    for section in ("Bass", "Tenor", "Alto", "Soprano"):
        shapes = {**measured[section], **others[section]}
        rings = {**MEASURED[section], **rings_of[section]}
        print(f"    // {section}\n    [")
        for letter, known_as in ROWS.items():
            vowel = known_as or letter
            mouth = shapes[vowel]
            first, second, _ = rings[vowel]
            numbers = ", ".join(str(v) for v in mouth.tolist())
            print(f'        Sung::new("{letter}", [{numbers}], {LENGTH_CM[section]}, ({first:.0f}.0, {second:.0f}.0)),')
            for _, rate in RATES:
                found = resonances(mouth, LENGTH_CM[section], rate)[:2]
                print(f"{section} {letter} at {rate} Hz: {found[0]:.0f} and {found[1]:.0f} Hz", file=sys.stderr)
            if np.any(mouth <= LOWEST) or np.any(mouth >= HIGHEST):
                print(f"{section} {letter} sits on a bound of the search", file=sys.stderr)
        print("    ],")


if __name__ == "__main__":
    main()
