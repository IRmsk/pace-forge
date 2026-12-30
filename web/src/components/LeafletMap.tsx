import type * as Leaflet from 'leaflet';
import { useEffect, useRef } from 'react';
import type { CheckpointItem, FenceItem } from '@/api/types';
import { cn } from '@/components/ui';
import {
  buildFitKey,
  type CoordLatLng,
  computeFitTargets,
  fenceRingsGcj,
  isValidCoord,
} from '@/lib/geo';

export interface LeafletMapProps {
  className?: string;
  heightClass?: string;
  fence?: FenceItem | null;
  checkpoints?: CheckpointItem[];
  /** 预览里「先于」了别人的打卡点序号（1-based），地图上套红环高亮（issue #193）。 */
  outOfOrderCheckpoints?: number[];
  track?: CoordLatLng[];
  showTrack?: boolean;
  startAnchor?: CoordLatLng | null;
  endAnchor?: CoordLatLng | null;
  drawnPoints?: CoordLatLng[];
  blockers?: CoordLatLng[][];
  activeBlocker?: CoordLatLng[];
  playbackPoint?: CoordLatLng | null;
  interactionMode?: 'none' | 'pick-start' | 'pick-end' | 'draw' | 'blocker' | 'delete-blocker';
  onDeleteBlocker?: (index: number) => void;
  onMapClick?: (lat: number, lng: number) => void;
}

// 没有任何坐标时的地图兜底视图：中国范围的粗略中心，配一级缩放。
// 不用某个学校的坐标——那会让所有未填坐标的用户以为自己的定位就在那儿。
const DEFAULT_MAP_CENTER: CoordLatLng = [35.0, 105.0];
const DEFAULT_MAP_ZOOM = 4;
const EMPTY_CHECKPOINTS: CheckpointItem[] = [];
const EMPTY_COORDS: CoordLatLng[] = [];
const EMPTY_POLYS: CoordLatLng[][] = [];
const EMPTY_NUMBERS: number[] = [];

export function LeafletMap({
  className,
  heightClass = 'h-[420px]',
  fence,
  checkpoints = EMPTY_CHECKPOINTS,
  outOfOrderCheckpoints = EMPTY_NUMBERS,
  track = EMPTY_COORDS,
  showTrack = true,
  startAnchor,
  endAnchor,
  drawnPoints = EMPTY_COORDS,
  blockers = EMPTY_POLYS,
  activeBlocker = EMPTY_COORDS,
  playbackPoint,
  interactionMode = 'none',
  onDeleteBlocker,
  onMapClick,
}: LeafletMapProps) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const mapRef = useRef<Leaflet.Map | null>(null);
  const layerGroupRef = useRef<Leaflet.LayerGroup | null>(null);
  const playbackRef = useRef<Leaflet.CircleMarker | null>(null);
  // 手绘轨迹单独一层：5000 个点时每个新点都 clearLayers() 重建整组，
  // 逐点卡顿。这里只 setLatLngs 更新这一条线，不进主 effect。
  const drawnRef = useRef<{
    line: Leaflet.Polyline | null;
    head: Leaflet.CircleMarker | null;
  }>({ line: null, head: null });
  const clickHandlerRef = useRef(onMapClick);
  const deleteRef = useRef(onDeleteBlocker);
  deleteRef.current = onDeleteBlocker;
  const modeRef = useRef(interactionMode);
  const lastFitKeyRef = useRef<string>('');
  const initAnchorRef = useRef(startAnchor);

  clickHandlerRef.current = onMapClick;
  modeRef.current = interactionMode;

  useEffect(() => {
    const L = window.L;
    const container = containerRef.current;
    if (!container || !L || mapRef.current) return;

    const initAnchor = initAnchorRef.current;
    const hasInitAnchor = Boolean(initAnchor && isValidCoord(initAnchor[0], initAnchor[1]));
    const map = L.map(container, {
      center: hasInitAnchor && initAnchor ? initAnchor : DEFAULT_MAP_CENTER,
      zoom: hasInitAnchor ? 16 : DEFAULT_MAP_ZOOM,
      zoomControl: true,
    });

    const normal = L.tileLayer(
      'https://webrd0{s}.is.autonavi.com/appmaptile?lang=zh_cn&size=1&scale=1&style=8&x={x}&y={y}&z={z}',
      { subdomains: ['1', '2', '3', '4'], maxZoom: 18, attribution: '高德地图' },
    );
    const satImg = L.tileLayer(
      'https://webst0{s}.is.autonavi.com/appmaptile?style=6&x={x}&y={y}&z={z}',
      { subdomains: ['1', '2', '3', '4'], maxZoom: 18, attribution: '高德影像' },
    );
    const satLbl = L.tileLayer(
      'https://webst0{s}.is.autonavi.com/appmaptile?style=8&x={x}&y={y}&z={z}',
      { subdomains: ['1', '2', '3', '4'], maxZoom: 18 },
    );
    const satGroup = L.layerGroup([satImg, satLbl]);

    satGroup.addTo(map);
    L.control.layers({ 标准底图: normal, 卫星影像: satGroup }).addTo(map);

    const group = L.layerGroup().addTo(map);
    mapRef.current = map;
    layerGroupRef.current = group;

    map.on('click', (ev: Leaflet.LeafletMouseEvent) => {
      if (modeRef.current !== 'none' && clickHandlerRef.current) {
        clickHandlerRef.current(ev.latlng.lat, ev.latlng.lng);
      }
    });

    // 只在容器尺寸真正变化时再通知 Leaflet 重算布局，避免每次数据刷新都触发视角抽动
    let lastW = container.clientWidth;
    let lastH = container.clientHeight;
    let ro: ResizeObserver | null = null;
    if (typeof ResizeObserver !== 'undefined') {
      ro = new ResizeObserver((entries) => {
        const rect = entries[0]?.contentRect;
        if (!rect) return;
        const w = Math.round(rect.width);
        const h = Math.round(rect.height);
        if (w > 0 && h > 0 && (w !== lastW || h !== lastH)) {
          lastW = w;
          lastH = h;
          map.invalidateSize({ pan: false });
        }
      });
      ro.observe(container);
    }

    return () => {
      ro?.disconnect();
      map.remove();
      mapRef.current = null;
      layerGroupRef.current = null;
      playbackRef.current = null;
      drawnRef.current = { line: null, head: null };
      lastFitKeyRef.current = '';
    };
  }, []);

  useEffect(() => {
    const el = containerRef.current;
    if (!el) return;
    el.style.cursor = interactionMode === 'none' ? '' : 'crosshair';
  }, [interactionMode]);

  useEffect(() => {
    const L = window.L;
    const map = mapRef.current;
    const group = layerGroupRef.current;
    if (!L || !map || !group) return;

    group.clearLayers();
    const fenceRings = fenceRingsGcj(fence);
    const cpCoords: CoordLatLng[] = [];

    // 围栏多边形（优先 GCJ-02）
    if (fence) {
      for (const ring of fenceRings) {
        L.polygon(ring, {
          color: '#10b981',
          weight: 2,
          fillColor: '#10b981',
          fillOpacity: 0.08,
          dashArray: '5 5',
        })
          .bindTooltip(fence.name || '校区围栏')
          .addTo(group);
      }
    }

    // 建筑禁区
    for (const [index, poly] of blockers.entries()) {
      if (poly.length >= 3) {
        const zone = L.polygon(poly, {
          color: '#e11d48',
          weight: 1.5,
          fillColor: '#e11d48',
          fillOpacity: interactionMode === 'delete-blocker' ? 0.45 : 0.2,
          interactive: interactionMode === 'delete-blocker',
          bubblingMouseEvents: false,
        }).addTo(group);
        if (interactionMode === 'delete-blocker')
          zone.on('click', () => deleteRef.current?.(index));
      }
    }
    if (activeBlocker.length >= 2) {
      L.polyline(activeBlocker, {
        color: '#f43f5e',
        weight: 2,
        dashArray: '4 4',
      }).addTo(group);
    }

    // 打卡点：圆圈里直接写序号（1-based，与日志 `#N` / 后端 `index` 同一套）。
    // 只画纯色圆点时，日志报「#4 先于 #1 被经过」在地图上根本找不出谁是谁（#193）。
    const outOfOrder = new Set(outOfOrderCheckpoints);
    checkpoints.forEach((cp, idx) => {
      const lat = cp.gcjLat ?? cp.lat;
      const lng = cp.gcjLng ?? cp.lng;
      if (!Number.isFinite(lat) || !Number.isFinite(lng)) return;
      const isMust = cp.isFixed === 1 || cp.isFixed === 2;
      const seq = cp.index ?? idx + 1;
      const color =
        cp.passed === true
          ? '#10b981'
          : cp.passed === false
            ? '#e11d48'
            : isMust
              ? '#f59e0b'
              : '#3b82f6';
      const size = isMust ? 24 : 20;
      const badgeClass = `cp-badge${outOfOrder.has(seq) ? ' cp-badge-warn' : ''}`;
      L.marker([lat, lng], {
        icon: L.divIcon({
          className: 'cp-badge-marker',
          html: `<span class="${badgeClass}" style="background:${color}">${seq}</span>`,
          iconSize: [size, size],
          iconAnchor: [size / 2, size / 2],
        }),
        keyboard: false,
        // 原来 circleMarker 的点击会冒泡到地图（手绘时点在地点上也照常添点），
        // Marker 默认不冒泡；显式打开，免得点准了徽标反而画不上。
        bubblingMouseEvents: true,
      })
        .bindTooltip(
          `${cp.name ? `#${seq} ${cp.name}` : `点位 #${seq}`}${isMust ? '（必经）' : ''}`,
        )
        .addTo(group);
      cpCoords.push([lat, lng]);
    });

    // 轨迹线
    if (showTrack && track.length >= 2) {
      L.polyline(track, {
        color: '#2563eb',
        weight: 4,
        opacity: 0.9,
      }).addTo(group);
      L.circleMarker(track[0], {
        radius: 6,
        color: '#10b981',
        fillColor: '#10b981',
        fillOpacity: 1,
      })
        .bindTooltip('起点')
        .addTo(group);
      L.circleMarker(track[track.length - 1], {
        radius: 6,
        color: '#e11d48',
        fillColor: '#e11d48',
        fillOpacity: 1,
      })
        .bindTooltip('终点')
        .addTo(group);
    }

    // 起点 / 终点锚点
    if (startAnchor) {
      L.marker(startAnchor, {
        icon: L.divIcon({
          className: 'anchor-marker',
          html: '<div class="anchor-cross"></div>',
          iconSize: [20, 20],
          iconAnchor: [10, 10],
        }),
      })
        .bindTooltip('定位锚点 / 起点')
        .addTo(group);
    }
    if (endAnchor) {
      L.circleMarker(endAnchor, {
        radius: 6,
        color: '#8b5cf6',
        fillColor: '#8b5cf6',
        fillOpacity: 0.9,
      })
        .bindTooltip('自定义终点')
        .addTo(group);
    }

    const fitTargets = computeFitTargets({
      fenceRings,
      checkpoints: cpCoords,
      track,
      showTrack,
      startAnchor,
      endAnchor,
    });
    const fitKey = buildFitKey(fitTargets);

    // 仅在几何视野指纹实际变化时调整缩放，防止按钮 loading / Toast / 表单编辑触发地图抽动
    if (interactionMode === 'none' && fitKey !== lastFitKeyRef.current) {
      lastFitKeyRef.current = fitKey;
      if (fitTargets.length >= 2) {
        const bounds = L.latLngBounds(fitTargets);
        if (bounds.isValid()) {
          map.fitBounds(bounds, { padding: [24, 24], maxZoom: 17, animate: false });
        }
      } else if (fitTargets.length === 1) {
        map.setView(fitTargets[0], 16, { animate: false });
      } else {
        map.setView(DEFAULT_MAP_CENTER, DEFAULT_MAP_ZOOM, { animate: false });
      }
    }
  }, [
    fence,
    checkpoints,
    outOfOrderCheckpoints,
    track,
    showTrack,
    startAnchor,
    endAnchor,
    blockers,
    activeBlocker,
    interactionMode,
  ]);

  // 手绘轨迹：增量更新，不参与上面的整组重绘。
  useEffect(() => {
    const L = window.L;
    const map = mapRef.current;
    if (!L || !map) return;
    const ref = drawnRef.current;
    if (drawnPoints.length === 0) {
      ref.line?.remove();
      ref.head?.remove();
      ref.line = null;
      ref.head = null;
      return;
    }
    if (!ref.line) {
      ref.line = L.polyline(drawnPoints, {
        color: '#f59e0b',
        weight: 3.5,
        opacity: 0.95,
      }).addTo(map);
    } else {
      ref.line.setLatLngs(drawnPoints);
    }
    if (!ref.head) {
      ref.head = L.circleMarker(drawnPoints[0], {
        radius: 5,
        color: '#f59e0b',
        fillColor: '#f59e0b',
        fillOpacity: 1,
      })
        .bindTooltip('手绘起点')
        .addTo(map);
    } else {
      ref.head.setLatLng(drawnPoints[0]);
    }
  }, [drawnPoints]);

  // 轨迹回放游标（独立更新，避免触发全图重绘）
  useEffect(() => {
    const L = window.L;
    const map = mapRef.current;
    if (!L || !map) return;
    if (!playbackPoint) {
      if (playbackRef.current) {
        playbackRef.current.remove();
        playbackRef.current = null;
      }
      return;
    }
    if (!playbackRef.current) {
      playbackRef.current = L.circleMarker(playbackPoint, {
        radius: 8,
        color: '#ffffff',
        weight: 2.5,
        fillColor: '#10b981',
        fillOpacity: 1,
      }).addTo(map);
    } else {
      playbackRef.current.setLatLng(playbackPoint);
    }
  }, [playbackPoint]);

  return (
    <div
      ref={containerRef}
      className={cn(
        'w-full overflow-hidden rounded-xl border border-[var(--border)]',
        heightClass,
        className,
      )}
    />
  );
}
