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
"""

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


def fit(section, starts, stay_near):
    shapes = {}
    for vowel, measured in MEASURED[section].items():
        start = np.array(starts[vowel], float)

        def cost(mouth):
            mouth = np.clip(mouth, LOWEST, HIGHEST)
            off = sum(w * distance(mouth, measured, LENGTH_CM[section], r) for w, r in RATES)
            return off + stay_near * np.sum(np.log(mouth / start) ** 2)

        shapes[vowel] = np.round(search(cost, start), 3)
    return shapes


def main():
    tenor = fit("Tenor", GUESS, 0.002)
    alto = fit("Alto", tenor, 0.01)
    fitted = {"Bass": fit("Bass", tenor, 0.01), "Tenor": tenor, "Alto": alto,
              "Soprano": fit("Soprano", alto, 0.01)}
    for section, shapes in fitted.items():
        print(f"    // {section}\n    [")
        for vowel, mouth in shapes.items():
            first, second, _ = MEASURED[section][vowel]
            numbers = ", ".join(str(v) for v in mouth.tolist())
            print(f"        Sung::new([{numbers}], {LENGTH_CM[section]}, ({first}.0, {second}.0)),")
            for _, rate in RATES:
                found = resonances(mouth, LENGTH_CM[section], rate)[:2]
                print(f"        // {rate} Hz: {found[0]:.0f} and {found[1]:.0f} Hz")
        print("    ],")


if __name__ == "__main__":
    main()
