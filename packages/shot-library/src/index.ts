import libraryJson from '../shot-library.json';
import type { ShotLibrary } from '@next-nle/contracts';

export const shotLibrary = libraryJson as unknown as ShotLibrary;

export function findShot(shotId: string) {
  return shotLibrary.shots.find((shot) => shot.shotId === shotId);
}
