/* 组件之间的 window 桥接：地图与刷跑面板之间仍有少量函数。
 * 外壳提供的会话状态走 useConsoleSession，不再挂到 window。 */
import type { CoordPair } from '../lib/track';
import type { Checkpoint, Fence, StartAt } from './api';

declare global {
  interface Window {
    __fences?: Fence[];

    setOut?: (text: string, err?: boolean) => void;
    readDur?: (dist: number) => number;
    altBody?: () => Record<string, unknown>;
    resolveStartAt?: (durMin?: number) => Promise<StartAt | null>;
    paceCloseRunReview?: () => void;

    paceInitDrawing?: () => void;
    paceSetDrawMode?: (on: boolean) => void;
    paceRedrawStrokes?: () => void;
    paceDrawPreview?: (coords: unknown, fence: Fence | null, checkpoints?: Checkpoint[]) => void;
    paceLocBody?: () => Record<string, unknown>;
    paceEndBody?: () => Record<string, unknown>;
    paceSetPickLocation?: (lat: number, lng: number, fromMap: boolean) => void;
    paceClearLoc?: () => void;
    useDrawing?: () => CoordPair[] | null;
    drawRecordTrack?: (pts: CoordPair[]) => void;
  }
}
