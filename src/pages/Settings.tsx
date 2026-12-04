import { useState } from "react";
import { api, errorText, type DbStatus, type User } from "@/lib/api";
import { ROLE_LABEL } from "@/lib/format";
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
    api.setDatabaseUrl(url).then((s) => { onDbChange(s); setMsg("Đã kết nối và cập nhật cấu trúc dữ liệu."); }).catch((e) => setMsg(errorText(e)));
  const addUser = () =>
    user && api.createUser(user.id, nu.username, nu.display_name, nu.role)
      .then(() => { setNu({ username: "", display_name: "", role: "MANAGER" }); onUsersChange(); setMsg("Đã tạo người dùng."); })
      .catch((e) => setMsg(errorText(e)));

  return (
    <div className="max-w-3xl space-y-4">
      <h1 className="text-xl font-semibold">Cài đặt</h1>
      {msg && <div className="rounded-md bg-muted p-3 text-sm">{msg}</div>}
      <Card>
        <CardHeader><CardTitle>Cơ sở dữ liệu PostgreSQL</CardTitle></CardHeader>
        <CardContent className="space-y-2 text-sm">
          <div>Trạng thái: {db?.connected ? <span className="text-emerald-700">đã kết nối ({db.url})</span> : <span className="text-red-700">chưa kết nối{db?.error ? `: ${db.error}` : ""}</span>}</div>
          <p className="text-xs text-muted-foreground">Mặc định app dùng cơ sở dữ liệu có sẵn trên máy này, không cần cài thêm gì. Chỉ nhập địa chỉ khi muốn dùng máy chủ PostgreSQL dùng chung.</p>
          <Label>Địa chỉ máy chủ ngoài (không bắt buộc; DATABASE_URL được ưu tiên)</Label>
          <div className="flex gap-2">
            <Input placeholder="postgres://user:password@localhost:5432/cham_cong" value={url} onChange={(e) => setUrl(e.target.value)} />
            <Button onClick={connect} disabled={!url}>Kết nối</Button>
            <Button variant="outline" onClick={() => api.setDatabaseUrl("").then((s) => { onDbChange(s); setMsg(s.connected ? "Đang dùng cơ sở dữ liệu có sẵn." : s.error); }).catch((e) => setMsg(errorText(e)))}>Dùng CSDL có sẵn</Button>
          </div>
        </CardContent>
      </Card>
      {db?.connected && (
        <Card>
          <CardHeader><CardTitle>Người dùng</CardTitle></CardHeader>
          <CardContent className="space-y-3">
            <Table>
              <THead><TR><TH>Tên</TH><TH>Tên đăng nhập</TH><TH>Vai trò</TH></TR></THead>
              <TBody>{users.map((u) => <TR key={u.id}><TD>{u.display_name}</TD><TD>{u.username}</TD><TD>{ROLE_LABEL[u.role] ?? u.role}</TD></TR>)}</TBody>
            </Table>
            {user?.role === "ADMIN" && (
              <div className="flex gap-2">
                <Input placeholder="tên đăng nhập" value={nu.username} onChange={(e) => setNu({ ...nu, username: e.target.value })} />
                <Input placeholder="Tên hiển thị" value={nu.display_name} onChange={(e) => setNu({ ...nu, display_name: e.target.value })} />
                <Select value={nu.role} onChange={(e) => setNu({ ...nu, role: e.target.value })}>
                  <option value="MANAGER">Quản lý</option><option value="VIEWER">Chỉ xem</option><option value="ADMIN">Quản trị</option>
                </Select>
                <Button onClick={addUser}>Thêm</Button>
              </div>
            )}
            <p className="text-xs text-muted-foreground">Chỉ Quản lý và Quản trị mới được duyệt, đánh dấu không hợp lệ hoặc mở lại chấm công, phân ca và chấp nhận lý do.</p>
          </CardContent>
        </Card>
      )}
    </div>
  );
}
