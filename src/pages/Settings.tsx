import { useState } from "react";
import { api, errorText, type DbStatus, type User } from "@/lib/api";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Input, Label, Select } from "@/components/ui/input";
import { Table, TBody, TD, TH, THead, TR } from "@/components/ui/table";

export default function SettingsPage({ db, onDbChange, user, users, onUsersChange }: {
  db: DbStatus | null; onDbChange: (s: DbStatus) => void; user?: User; users: User[]; onUsersChange: () => void;
}) {
  const [url, setUrl] = useState("");
  const [msg, setMsg] = useState<string | null>(null);
  const [nu, setNu] = useState({ username: "", display_name: "", role: "MANAGER" });

  const connect = () =>
    api.setDatabaseUrl(url).then((s) => { onDbChange(s); setMsg("Connected and migrated."); }).catch((e) => setMsg(errorText(e)));
  const addUser = () =>
    user && api.createUser(user.id, nu.username, nu.display_name, nu.role)
      .then(() => { setNu({ username: "", display_name: "", role: "MANAGER" }); onUsersChange(); setMsg("User created."); })
      .catch((e) => setMsg(errorText(e)));

  return (
    <div className="max-w-3xl space-y-4">
      <h1 className="text-xl font-semibold">Settings</h1>
      {msg && <div className="rounded-md bg-muted p-3 text-sm">{msg}</div>}
      <Card>
        <CardHeader><CardTitle>PostgreSQL database</CardTitle></CardHeader>
        <CardContent className="space-y-2 text-sm">
          <div>Status: {db?.connected ? <span className="text-emerald-700">connected ({db.url})</span> : <span className="text-red-700">not connected{db?.error ? `: ${db.error}` : ""}</span>}</div>
          <p className="text-xs text-muted-foreground">By default the app runs its own database on this PC; nothing needs to be installed. Enter a URL only to use a shared PostgreSQL server instead.</p>
          <Label>External server URL (optional; DATABASE_URL overrides it)</Label>
          <div className="flex gap-2">
            <Input placeholder="postgres://user:password@localhost:5432/cham_cong" value={url} onChange={(e) => setUrl(e.target.value)} />
            <Button onClick={connect} disabled={!url}>Connect</Button>
            <Button variant="outline" onClick={() => api.setDatabaseUrl("").then((s) => { onDbChange(s); setMsg(s.connected ? "Using the built-in database." : s.error); }).catch((e) => setMsg(errorText(e)))}>Use built-in</Button>
          </div>
        </CardContent>
      </Card>
      {db?.connected && (
        <Card>
          <CardHeader><CardTitle>Users</CardTitle></CardHeader>
          <CardContent className="space-y-3">
            <Table>
              <THead><TR><TH>Name</TH><TH>Username</TH><TH>Role</TH></TR></THead>
              <TBody>{users.map((u) => <TR key={u.id}><TD>{u.display_name}</TD><TD>{u.username}</TD><TD>{u.role}</TD></TR>)}</TBody>
            </Table>
            {user?.role === "ADMIN" && (
              <div className="flex gap-2">
                <Input placeholder="username" value={nu.username} onChange={(e) => setNu({ ...nu, username: e.target.value })} />
                <Input placeholder="Display name" value={nu.display_name} onChange={(e) => setNu({ ...nu, display_name: e.target.value })} />
                <Select value={nu.role} onChange={(e) => setNu({ ...nu, role: e.target.value })}>
                  <option>MANAGER</option><option>VIEWER</option><option>ADMIN</option>
                </Select>
                <Button onClick={addUser}>Add</Button>
              </div>
            )}
            <p className="text-xs text-muted-foreground">Only MANAGER and ADMIN users can approve, reject or reopen attendance.</p>
          </CardContent>
        </Card>
      )}
    </div>
  );
}
