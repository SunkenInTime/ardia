export type VoiceSource = "x" | "discord" | "youtube";

export interface Voice {
  id: string;
  quote: string;
  name: string;
  handle: string;
  verifiedOnX?: boolean;
  source: VoiceSource;
  sourceLabel: string;
  href: string;
  avatar: string;
  featured?: boolean;
}

export const VOICES: Voice[] = [
  {
    id: "mkbhd",
    quote:
      "It's much faster. It lets you switch engines between WebKit and Chromium, which I think is pretty cool.",
    name: "Marques Brownlee",
    handle: "@MKBHD",
    verifiedOnX: true,
    source: "youtube",
    sourceLabel: "Waveform",
    href: "https://www.youtube.com/watch?v=Fbb5gX2CvoM&t=376s",
    avatar: "mkbhd",
    featured: true,
  },
  {
    id: "theo",
    quote: "Enjoying Ardia a lot.",
    name: "Theo",
    handle: "@theo",
    verifiedOnX: true,
    source: "x",
    sourceLabel: "X",
    href: "https://x.com/theo/status/2125707693369483351",
    avatar: "theo",
    featured: true,
  },
  {
    id: "davidimel",
    quote: "You've made a great browser here! Congrats.",
    name: "David Imel",
    handle: "@Davidimel",
    verifiedOnX: true,
    source: "x",
    sourceLabel: "X",
    href: "https://x.com/Davidimel/status/2133619426880803303",
    avatar: "davidimel",
  },
  {
    id: "quinnypig",
    quote: "I was chatting with @theo, he mentioned @ardiabrowser, and holy SHIT do not sleep on this thing.",
    name: "Corey Quinn",
    handle: "@QuinnyPig",
    verifiedOnX: true,
    source: "x",
    sourceLabel: "X",
    href: "https://x.com/QuinnyPig/status/2134034382126223717",
    avatar: "quinnypig",
  },
  {
    id: "itsomsarraf",
    quote:
      "Just switched to Ardia, it's so cool. Onboarding was top notch, really polished product",
    name: "Om Sarraf",
    handle: "@itsOmSarraf_",
    verifiedOnX: true,
    source: "x",
    sourceLabel: "X",
    href: "https://x.com/itsOmSarraf_/status/2121178658199212285",
    avatar: "itsomsarraf",
  },
  {
    id: "sprice",
    quote:
      "Ardia is the most beautiful software experience I’ve had in ages.",
    name: "Shawn Price",
    handle: "@sprice",
    verifiedOnX: true,
    source: "x",
    sourceLabel: "X",
    href: "https://x.com/sprice/status/2120957453827440893",
    avatar: "sprice",
  },
  {
    id: "andywang",
    quote: "I tried everything, they all suck except… ardia.dev. I would pay to see it maintained",
    name: "Andy",
    handle: "@andywang",
    verifiedOnX: true,
    source: "x",
    sourceLabel: "X",
    href: "https://x.com/andywang/status/2114119736099582415",
    avatar: "andywang",
  },
  {
    id: "mielke_jack",
    quote:
      "I basically tried every browser in the game this week and came away with this one as my favorite",
    name: "Jack Mielke",
    handle: "@mielke_jack",
    verifiedOnX: true,
    source: "x",
    sourceLabel: "X",
    href: "https://x.com/mielke_jack/status/2115262317554475497",
    avatar: "mielke_jack",
  },
  {
    id: "thaetos",
    quote: "ardia is the most refined clone i've ever tried. its better than Zen too imo",
    name: "Thaetos",
    handle: "thaetos",
    source: "discord",
    sourceLabel: "Discord",
    href: "https://discord.com/channels/1560507457376354414/1560507459448082478/1563327790957203487",
    avatar: "thaetos",
  },
];
