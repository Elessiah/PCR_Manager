import { Outlet } from 'react-router';
import Sidebar from './Sidebar';
import Topbar from './Topbar';
import FirstSetupModal from './FirstSetupModal';

export default function AppShell() {
  return (
    <div className="grid grid-cols-[240px_1fr] grid-rows-[minmax(0,1fr)] h-screen bg-bg">
      <Sidebar />
      <main className="min-h-0 overflow-auto flex flex-col">
        <Topbar />
        <div className="shrink-0 px-8 pt-7 pb-14 max-w-[1320px] mx-auto w-full">
          <Outlet />
        </div>
      </main>
      <FirstSetupModal />
    </div>
  );
}
