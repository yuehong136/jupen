//! 任务栏图标的右键列表：写一句、设置。点了就是带着参数再启动一次，交给已经开着的那个。

use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Shell::Common::{IObjectArray, IObjectCollection};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{DestinationList, EnumerableObjectCollection, ICustomDestinationList, IShellLinkW, ShellLink};
use windows::core::{GUID, HSTRING, Interface, Result};

/// 列表里显示的名字（System.Title）。
const TITLE: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xf29f85e0_4ff9_1068_ab91_08002b27b3d9), pid: 2 };

/// 登记两项。会等系统，别在界面线程上调用。
pub fn offer(id: &str, items: &[(&str, &str)]) -> Result<()> {
    // SAFETY: 整个过程都在这个线程上，结束时配对地放开。
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let done = list(id, items);
        CoUninitialize();
        done
    }
}

unsafe fn list(id: &str, items: &[(&str, &str)]) -> Result<()> {
    let me = std::env::current_exe().map_err(|_| -> windows::core::Error { windows::Win32::Foundation::E_FAIL.into() })?;
    let me = HSTRING::from(me.as_os_str());
    // SAFETY: 都是普通的 COM 调用，字符串在用完以前一直活着。
    unsafe {
        let list: ICustomDestinationList = CoCreateInstance(&DestinationList, None, CLSCTX_INPROC_SERVER)?;
        list.SetAppID(&HSTRING::from(id))?;
        let mut room = 0;
        let _removed: IObjectArray = list.BeginList(&mut room)?;
        let tasks: IObjectCollection = CoCreateInstance(&EnumerableObjectCollection, None, CLSCTX_INPROC_SERVER)?;
        for (title, argument) in items {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.SetPath(&me)?;
            link.SetArguments(&HSTRING::from(*argument))?;
            link.SetIconLocation(&me, 0)?;
            let store: IPropertyStore = link.cast()?;
            store.SetValue(&TITLE, &PROPVARIANT::from(*title))?;
            store.Commit()?;
            tasks.AddObject(&link)?;
        }
        list.AddUserTasks(&tasks.cast::<IObjectArray>()?)?;
        list.CommitList()
    }
}
