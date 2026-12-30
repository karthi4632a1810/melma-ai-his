-- Stored Lab & Discharge Reports cached in MinIO / S3 object storage
CREATE TABLE IF NOT EXISTS stored_reports (
  id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
  report_kind TEXT NOT NULL CHECK (report_kind IN ('lab', 'discharge')),
  order_id TEXT,
  ip_id TEXT,
  ip_no TEXT,
  uhid TEXT,
  patient_name TEXT,
  is_culture BOOLEAN NOT NULL DEFAULT FALSE,
  title TEXT NOT NULL,
  object_key_pdf TEXT NOT NULL,
  object_key_json TEXT NOT NULL,
  object_key_html TEXT NOT NULL,
  sha256_hex TEXT NOT NULL,
  size_bytes BIGINT NOT NULL DEFAULT 0,
  fetched_by UUID REFERENCES users(id) ON DELETE SET NULL,
  fetched_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_stored_reports_lab_order
  ON stored_reports(report_kind, order_id)
  WHERE report_kind = 'lab' AND order_id IS NOT NULL;

CREATE UNIQUE INDEX IF NOT EXISTS idx_stored_reports_discharge_ip
  ON stored_reports(report_kind, ip_id)
  WHERE report_kind = 'discharge' AND ip_id IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_stored_reports_uhid
  ON stored_reports(uhid) WHERE uhid IS NOT NULL;
