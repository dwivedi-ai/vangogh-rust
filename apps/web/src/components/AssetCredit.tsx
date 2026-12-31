import { useState } from "react";
import { Button, Dialog, DialogContent, Field, Input } from "@vangogh/ui";
import { IconImage } from "@vangogh/ui/icons";
import { type ProjectAsset } from "../api";
import { errorMessage, useUpdateAsset } from "../api/queries";

export function MetadataEditor({ projectId, asset, close }: { projectId: string; asset: ProjectAsset; close: () => void }) {
  const save = useUpdateAsset(projectId, asset);
  const [generated, setGenerated] = useState(asset.origin === "generated");
  const [url, setUrl] = useState(/^https?:\/\//i.test(asset.origin) ? asset.origin : "");
  const [invalid, setInvalid] = useState(false);
  const [attribution, setAttribution] = useState(asset.attribution === "unknown" ? "" : asset.attribution);
  const [license, setLicense] = useState(asset.license === "unknown" ? "" : asset.license);

  function submit() {
    let origin = generated ? "generated" : asset.origin === "generated" ? "unknown" : "";
    if (!generated && url.trim()) {
      try {
        const parsed = new URL(url.trim());
        if (parsed.protocol !== "http:" && parsed.protocol !== "https:") return setInvalid(true);
        parsed.username = parsed.password = parsed.search = parsed.hash = "";
        origin = parsed.href;
      } catch {
        setInvalid(true);
        return;
      }
    }
    save.mutate({ origin, attribution: attribution.trim(), license: license.trim() }, { onSuccess: close });
  }

  return <Dialog open onOpenChange={(open) => { if (!open && !save.isPending) close(); }}>
    <DialogContent title="Edit asset details" icon={<IconImage />} width="large"
      description={`${asset.path} · Revision ${asset.hash.slice(0, 12)} only`}
      footer={<>
        <Button variant="ghost" disabled={save.isPending} onClick={close}>Cancel</Button>
        <Button variant="primary" loading={save.isPending} onClick={submit}>Save details</Button>
      </>}>
      <label className="dialog-check">
        <input type="checkbox" checked={generated} disabled={save.isPending}
          onChange={(e) => { setGenerated(e.target.checked); setInvalid(false); }} /> Generated artwork
      </label>
      <Field label="Source URL" htmlFor="asset-source" error={invalid ? "Use an HTTP or HTTPS source URL." : null}>
        <Input id="asset-source" value={url} invalid={invalid} placeholder={generated ? "Generated" : "Keep existing source"} disabled={save.isPending || generated}
          onChange={(e) => { setUrl(e.target.value); setInvalid(false); }} />
      </Field>
      {!generated && <p className="u-muted">
        {asset.origin === "generated" ? "Leave blank for unknown source." : "Leave blank to keep the source."} Credentials, query and fragment are removed.
      </p>}
      <Field label="Attribution" htmlFor="asset-credit">
        <Input id="asset-credit" value={attribution} placeholder="Unknown" disabled={save.isPending} onChange={(e) => setAttribution(e.target.value)} />
      </Field>
      <Field label="License" htmlFor="asset-license">
        <Input id="asset-license" value={license} placeholder="Unknown" disabled={save.isPending} onChange={(e) => setLicense(e.target.value)} />
      </Field>
      {!invalid && save.error && <p role="alert" className="dialog-note" data-tone="danger">{errorMessage(save.error)}</p>}
    </DialogContent>
  </Dialog>;
}
