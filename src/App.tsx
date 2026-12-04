import { useEffect, useState } from "react";
import { AlarmClock, BarChart3, CalendarDays, ClipboardCheck, Clock, FileUp, Settings as SettingsIcon } from "lucide-react";
import { api, errorText, type DbStatus, type User } from "@/lib/api";
import { ROLE_LABEL } from "@/lib/format";
import { cn } from "@/lib/utils";
import { Select } from "@/components/ui/input";
import DashboardPage from "@/pages/Dashboard";
import ImportPage from "@/pages/Import";
import MonitoringPage from "@/pages/Monitoring";
import ReconciliationPage from "@/pages/Reconciliation";
import ReportsPage from "@/pages/Reports";
import SchedulePage from "@/pages/Schedule";
import SettingsPage from "@/pages/Settings";

const PAGES = [
  { id: "dashboard", label: "Tổng quan", icon: BarChart3 },
  { id: "monitoring", label: "Đi trễ & quên chấm công", icon: AlarmClock },
  { id: "schedule", label: "Phân ca", icon: CalendarDays },
  { id: "import", label: "Nhập Excel", icon: FileUp },
  { id: "reconciliation", label: "Đối chiếu chấm công", icon: ClipboardCheck },
  { id: "reports", label: "Giờ công (đã duyệt)", icon: Clock },
  { id: "settings", label: "Cài đặt", icon: SettingsIcon },
] as const;
type PageId = (typeof PAGES)[number]["id"];

export default function App() {
  const [page, setPage] = useState<PageId>("dashboard");
  const [db, setDb] = useState<DbStatus | null>(null);
  const [users, setUsers] = useState<User[]>([]);
  const [userId, setUserId] = useState<string>(() => localStorage.getItem("currentUser") ?? "");

  const refreshDb = () =>
    api.dbStatus().then(setDb).catch((e) => setDb({ connected: false, url: "", error: errorText(e) }));
  const refreshUsers = () =>
    api.listUsers().then((u) => {
      setUsers(u);
      if (!u.some((x) => x.id === userId) && u[0]) setUserId(u[0].id);
    });

  useEffect(() => { refreshDb(); }, []);
  useEffect(() => { if (db?.connected) refreshUsers(); }, [db?.connected]);
  useEffect(() => { if (userId) localStorage.setItem("currentUser", userId); }, [userId]);

  const user = users.find((u) => u.id === userId);
  const ready = db?.connected && user;

  return (
    <div className="flex h-screen">
      <aside className="w-60 shrink-0 border-r bg-background p-3">
        <div className="px-2 py-3 text-base font-semibold">Chấm Công NV</div>
        <nav className="space-y-1">
          {PAGES.map((p) => (
            <button
              key={p.id}
              onClick={() => setPage(p.id)}
              className={cn(
                "flex w-full items-center gap-2 rounded-md px-2 py-2 text-left text-sm",
                page === p.id ? "bg-primary text-primary-foreground" : "hover:bg-accent",
              )}
            >
              <p.icon className="h-4 w-4" /> {p.label}
            </button>
          ))}
        </nav>
      </aside>
      <main className="flex min-w-0 flex-1 flex-col">
        <header className="flex items-center justify-end gap-3 border-b bg-background px-6 py-2 text-sm">
          <span className={cn("text-xs", db?.connected ? "text-emerald-700" : "text-red-600")}>
            {db == null ? "Đang khởi động cơ sở dữ liệu…" : db.connected ? `CSDL: ${db.url}` : "Chưa kết nối cơ sở dữ liệu"}
          </span>
          {users.length > 0 && (
            <Select className="h-8 w-56" value={userId} onChange={(e) => setUserId(e.target.value)} title="Người đang thao tác">
              {users.filter((u) => u.is_active).map((u) => (
                <option key={u.id} value={u.id}>{u.display_name} ({ROLE_LABEL[u.role] ?? u.role})</option>
              ))}
            </Select>
          )}
        </header>
        <div className="flex-1 overflow-auto p-6">
          {page === "settings" || !ready ? (
            <SettingsPage db={db} onDbChange={(s) => setDb(s)} user={user} users={users} onUsersChange={refreshUsers} />
          ) : page === "dashboard" ? (
            <DashboardPage onOpenMonitoring={() => setPage("monitoring")} />
          ) : page === "monitoring" ? (
            <MonitoringPage user={user} />
          ) : page === "schedule" ? (
            <SchedulePage user={user} />
          ) : page === "import" ? (
            <ImportPage user={user} />
          ) : page === "reconciliation" ? (
            <ReconciliationPage user={user} />
          ) : (
            <ReportsPage />
          )}
        </div>
      </main>
    </div>
  );
}
