/* 地图实例由 MapView 持有；刷跑面板只需要请求一次“重新量尺寸”，
 * 不用把 Leaflet 实例或 window 函数暴露出去。 */
type Invalidator = () => void;

let invalidator: Invalidator | null = null;

/// 注册当前地图的尺寸刷新函数；返回注销函数。
export function registerMapInvalidator(fn: Invalidator): () => void {
  invalidator = fn;
  return () => {
    if (invalidator === fn) invalidator = null;
  };
}

/// 让地图按当前容器尺寸重新计算视口。没有挂载地图时是空操作。
export function invalidateMapSize(): void {
  invalidator?.();
}
