use super::vision_types::{DetectionBox, SceneMetrics, VisionConfig, VisionEngineMode};
use std::collections::VecDeque;

const GRID_COLS: usize = 8;
const GRID_ROWS: usize = 6;

#[derive(Debug, Default)]
pub struct SpatialFrameAnalyzer {
    prev_session_id: Option<String>,
    prev_generation: u64,
    prev_width: u32,
    prev_height: u32,
    prev_luma: Vec<u8>,
}

impl SpatialFrameAnalyzer {
    pub fn reset(&mut self) {
        self.prev_session_id = None;
        self.prev_generation = 0;
        self.prev_width = 0;
        self.prev_height = 0;
        self.prev_luma.clear();
    }

    pub fn analyze(
        &mut self,
        session_id: &str,
        generation: u64,
        width: u32,
        height: u32,
        bgra: &[u8],
        config: &VisionConfig,
    ) -> (SceneMetrics, Vec<DetectionBox>) {
        let expected_len = (width as usize).saturating_mul(height as usize).saturating_mul(4);
        if width < 8 || height < 8 || bgra.len() < expected_len {
            return (SceneMetrics::default(), Vec::new());
        }

        let roi_x0 = ((config.roi.x * width as f64).floor() as usize).min(width as usize - 1);
        let roi_y0 = ((config.roi.y * height as f64).floor() as usize).min(height as usize - 1);
        let roi_x1 = (((config.roi.x + config.roi.width) * width as f64).ceil() as usize)
            .clamp(roi_x0 + 1, width as usize);
        let roi_y1 = (((config.roi.y + config.roi.height) * height as f64).ceil() as usize)
            .clamp(roi_y0 + 1, height as usize);

        let roi_w = roi_x1 - roi_x0;
        let roi_h = roi_y1 - roi_y0;
        if roi_w < GRID_COLS || roi_h < GRID_ROWS {
            return (SceneMetrics::default(), Vec::new());
        }

        let total_pixels = (width as usize) * (height as usize);
        let mut current_luma = vec![0u8; total_pixels];

        let has_prev = config.enable_motion_detection
            && self.prev_session_id.as_deref() == Some(session_id)
            && self.prev_generation == generation
            && self.prev_width == width
            && self.prev_height == height
            && self.prev_luma.len() == total_pixels;

        let mut luma_sum: u64 = 0;
        let mut luma_sq_sum: u64 = 0;
        let mut motion_sum: u64 = 0;
        let mut edge_sum: u64 = 0;
        let mut sampled_count: u64 = 0;

        let mut cell_luma_sum = [0u64; GRID_COLS * GRID_ROWS];
        let mut cell_edge_sum = [0u64; GRID_COLS * GRID_ROWS];
        let mut cell_motion_sum = [0u64; GRID_COLS * GRID_ROWS];
        let mut cell_count = [0u64; GRID_COLS * GRID_ROWS];

        for y in roi_y0..roi_y1 {
            let cy = (((y - roi_y0) * GRID_ROWS) / roi_h).min(GRID_ROWS - 1);
            for x in roi_x0..roi_x1 {
                let idx = y * (width as usize) + x;
                let off = idx * 4;
                let b = bgra[off] as u32;
                let g = bgra[off + 1] as u32;
                let r = bgra[off + 2] as u32;
                let luma = ((29 * b + 150 * g + 77 * r) >> 8) as u8;
                current_luma[idx] = luma;

                let luma_u64 = luma as u64;
                luma_sum += luma_u64;
                luma_sq_sum += luma_u64 * luma_u64;
                sampled_count += 1;

                let edge_h = if x > roi_x0 { luma.abs_diff(current_luma[idx - 1]) as u64 } else { 0 };
                let edge_v = if y > roi_y0 { luma.abs_diff(current_luma[idx - width as usize]) as u64 } else { 0 };
                let edge = edge_h.max(edge_v);
                edge_sum += edge;

                let motion = if has_prev { luma.abs_diff(self.prev_luma[idx]) as u64 } else { 0 };
                motion_sum += motion;

                let cx = (((x - roi_x0) * GRID_COLS) / roi_w).min(GRID_COLS - 1);
                let cell = cy * GRID_COLS + cx;
                cell_luma_sum[cell] += luma_u64;
                cell_edge_sum[cell] += edge;
                cell_motion_sum[cell] += motion;
                cell_count[cell] += 1;
            }
        }

        self.prev_session_id = Some(session_id.to_string());
        self.prev_generation = generation;
        self.prev_width = width;
        self.prev_height = height;
        self.prev_luma = current_luma;

        let n = sampled_count.max(1) as f64;
        let mean_luma = (luma_sum as f64) / n;
        let variance = ((luma_sq_sum as f64) / n - mean_luma * mean_luma).max(0.0);
        let std_dev = variance.sqrt();

        let scene = SceneMetrics {
            mean_luminance: (mean_luma / 255.0).clamp(0.0, 1.0),
            contrast_score: (std_dev / 128.0).clamp(0.0, 1.0),
            motion_ratio: if has_prev { ((motion_sum as f64) / (n * 255.0)).clamp(0.0, 1.0) } else { 0.0 },
            edge_density: ((edge_sum as f64) / (n * 255.0)).clamp(0.0, 1.0),
        };

        let mut cell_scores = [0.0f64; GRID_COLS * GRID_ROWS];
        let mut cell_motion = [0.0f64; GRID_COLS * GRID_ROWS];
        let mut cell_brightness = [0.0f64; GRID_COLS * GRID_ROWS];

        for i in 0..(GRID_COLS * GRID_ROWS) {
            let cnt = cell_count[i].max(1) as f64;
            let avg_luma = (cell_luma_sum[i] as f64) / cnt;
            let avg_edge = (cell_edge_sum[i] as f64) / (cnt * 255.0);
            let avg_mot = if has_prev { (cell_motion_sum[i] as f64) / (cnt * 255.0) } else { 0.0 };
            let luma_delta = ((avg_luma - mean_luma).abs() / 128.0).clamp(0.0, 1.0);
            let score = (avg_edge * 2.4 + luma_delta * 0.85 + avg_mot * 2.8).clamp(0.0, 0.99);
            cell_scores[i] = score;
            cell_motion[i] = avg_mot.clamp(0.0, 1.0);
            cell_brightness[i] = (avg_luma / 255.0).clamp(0.0, 1.0);
        }

        let mut visited = [false; GRID_COLS * GRID_ROWS];
        let mut boxes = Vec::new();
        let cell_w_norm = (roi_w as f64 / width as f64) / GRID_COLS as f64;
        let cell_h_norm = (roi_h as f64 / height as f64) / GRID_ROWS as f64;
        let origin_x_norm = roi_x0 as f64 / width as f64;
        let origin_y_norm = roi_y0 as f64 / height as f64;

        for start in 0..(GRID_COLS * GRID_ROWS) {
            if visited[start] || cell_scores[start] < config.confidence_threshold {
                continue;
            }
            visited[start] = true;
            let mut queue = VecDeque::new();
            queue.push_back(start);

            let mut min_cx = start % GRID_COLS;
            let mut max_cx = min_cx;
            let mut min_cy = start / GRID_COLS;
            let mut max_cy = min_cy;
            let mut peak_conf = cell_scores[start];
            let mut peak_mot = cell_motion[start];
            let mut peak_luma = cell_brightness[start];

            while let Some(curr) = queue.pop_front() {
                let cx = curr % GRID_COLS;
                let cy = curr / GRID_COLS;
                min_cx = min_cx.min(cx);
                max_cx = max_cx.max(cx);
                min_cy = min_cy.min(cy);
                max_cy = max_cy.max(cy);
                if cell_scores[curr] > peak_conf {
                    peak_conf = cell_scores[curr];
                    peak_mot = cell_motion[curr];
                    peak_luma = cell_brightness[curr];
                }
                let neighbors = [
                    if cx > 0 { Some(curr - 1) } else { None },
                    if cx + 1 < GRID_COLS { Some(curr + 1) } else { None },
                    if cy > 0 { Some(curr - GRID_COLS) } else { None },
                    if cy + 1 < GRID_ROWS { Some(curr + GRID_COLS) } else { None },
                ];
                for next in neighbors.into_iter().flatten() {
                    if !visited[next] && cell_scores[next] >= config.confidence_threshold {
                        visited[next] = true;
                        queue.push_back(next);
                    }
                }
            }

            let is_moving = peak_mot >= 0.08;
            let (label, class_id) = match config.mode {
                VisionEngineMode::LocalModelPipeline => {
                    let prefix = config.model_label.as_deref().unwrap_or("Modelo Local");
                    if is_moving { (format!("{prefix} - Entidade dinamica"), 1) }
                    else { (format!("{prefix} - Objeto estrutural"), 2) }
                }
                VisionEngineMode::NativeSpatialAnalyzer => {
                    if is_moving { ("Regiao em movimento".to_string(), 1) }
                    else { ("Regiao de alto contraste".to_string(), 2) }
                }
            };

            let x = (origin_x_norm + min_cx as f64 * cell_w_norm).clamp(0.0, 1.0);
            let y = (origin_y_norm + min_cy as f64 * cell_h_norm).clamp(0.0, 1.0);
            let w = (((max_cx - min_cx + 1) as f64) * cell_w_norm).min(1.0 - x);
            let h = (((max_cy - min_cy + 1) as f64) * cell_h_norm).min(1.0 - y);

            boxes.push(DetectionBox {
                id: format!("det-{}-{}-{}", boxes.len() + 1, min_cx, min_cy),
                label,
                class_id,
                confidence: (peak_conf * 1000.0).round() / 1000.0,
                x: (x * 10000.0).round() / 10000.0,
                y: (y * 10000.0).round() / 10000.0,
                width: (w * 10000.0).round() / 10000.0,
                height: (h * 10000.0).round() / 10000.0,
                motion_score: (peak_mot * 1000.0).round() / 1000.0,
                luminance: (peak_luma * 1000.0).round() / 1000.0,
            });
        }

        boxes.sort_by(|a, b| b.confidence.partial_cmp(&a.confidence).unwrap_or(std::cmp::Ordering::Equal));
        boxes.truncate(config.max_detections);
        (scene, boxes)
    }
}