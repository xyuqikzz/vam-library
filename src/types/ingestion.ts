export interface IngestionGroup {
  package_id: string
  source: string
  destination: string
  incoming: boolean
  repair?: { changes: { line: number; column: number; kind: string; name?: string }[]; dependency_count: number; content_count: number; structural?: boolean; missing_content?: string[]; preserved_dependency_count?: number; merged_dependency_count?: number } | null
  retired: { path: string; size: number; modified: string }[]
}

export interface IngestionPreview {
  plan_id: string
  source_dir: string
  target_dir: string
  total_files: number
  move_count: number
  retire_count: number
  skipped: number
  warnings: string[]
  repair_checked?: boolean
  repair_issues?: { source: string; problem: { code: string; detail: string } }[]
  groups: IngestionGroup[]
  extracted_archive_count?: number
  extracted_var_count?: number
  nested_archive_count?: number
}

/** Metadata from the exact file in the preview, including files outside the library. */
export interface IngestionResource {
  id: string
  creator: string
  name: string
  version: number
  size_bytes: number
  resource_types: string[]
  description: string | null
  dependencies: string[]
  content_count: number
  thumbnail: string | null
  thumbnail_error: string | null
}
