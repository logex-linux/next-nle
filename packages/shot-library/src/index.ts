import libraryJson from '../shot-library.json';
import type { ShotLibrary } from '@next-nle/contracts';

/** Published semantic index (generated from the TypeScript definitions; see scripts/build-index.ts). */
export const shotLibrary = libraryJson as unknown as ShotLibrary;

export function findShot(shotId: string) {
  return shotLibrary.shots.find((shot) => shot.shotId === shotId);
}

export * from './library';
export * from './search';
export * from './samples';
export * from './web-scene-recipes';
export type { LibraryShot, LibraryShotDefinition, ShotSamples } from './types';
export { typeRamp } from './design/kit';
