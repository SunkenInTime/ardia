import type { ImageMetadata } from "astro";
import andywang from "../../assets/voices/andywang.jpg";
import davidimel from "../../assets/voices/davidimel.jpg";
import itsomsarraf from "../../assets/voices/itsomsarraf.jpg";
import mielkeJack from "../../assets/voices/mielke_jack.jpg";
import mkbhd from "../../assets/voices/mkbhd.jpg";
import quinnypig from "../../assets/voices/quinnypig.jpg";
import sprice from "../../assets/voices/sprice.jpg";
import thaetos from "../../assets/voices/thaetos.png";
import theo from "../../assets/voices/theo.jpg";

export const avatars: Record<string, ImageMetadata> = {
  andywang,
  davidimel,
  itsomsarraf,
  mielke_jack: mielkeJack,
  mkbhd,
  quinnypig,
  sprice,
  thaetos,
  theo,
};
