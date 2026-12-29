// Interface definitions of the Windows Package Manager (winget, MIT license), generated with windows-bindgen 0.61.1
// from Microsoft.Management.Deployment.winmd of App Installer 1.30. Do not edit by hand.

#![allow(
    non_snake_case,
    non_upper_case_globals,
    non_camel_case_types,
    dead_code,
    clippy::all
)]

pub mod Microsoft {
    pub mod Management {
        pub mod Deployment {
            #[repr(transparent)]
            #[derive(Clone, Debug, Eq, PartialEq)]
            pub struct CatalogPackage(windows_core::IUnknown);
            windows_core::imp::interface_hierarchy!(
                CatalogPackage,
                windows_core::IUnknown,
                windows_core::IInspectable
            );
            impl CatalogPackage {
                pub fn Id(&self) -> windows_core::Result<windows_core::HSTRING> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).Id)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| core::mem::transmute(result__))
                    }
                }
                pub fn Name(&self) -> windows_core::Result<windows_core::HSTRING> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).Name)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| core::mem::transmute(result__))
                    }
                }
                pub fn InstalledVersion(&self) -> windows_core::Result<PackageVersionInfo> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).InstalledVersion)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .and_then(|| windows_core::Type::from_abi(result__))
                    }
                }
                pub fn AvailableVersions(
                    &self,
                ) -> windows_core::Result<windows_collections::IVectorView<PackageVersionId>>
                {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).AvailableVersions)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .and_then(|| windows_core::Type::from_abi(result__))
                    }
                }
                pub fn DefaultInstallVersion(&self) -> windows_core::Result<PackageVersionInfo> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).DefaultInstallVersion)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .and_then(|| windows_core::Type::from_abi(result__))
                    }
                }
                pub fn GetPackageVersionInfo<P0>(
                    &self,
                    versionkey: P0,
                ) -> windows_core::Result<PackageVersionInfo>
                where
                    P0: windows_core::Param<PackageVersionId>,
                {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).GetPackageVersionInfo)(
                            windows_core::Interface::as_raw(this),
                            versionkey.param().abi(),
                            &mut result__,
                        )
                        .and_then(|| windows_core::Type::from_abi(result__))
                    }
                }
                pub fn IsUpdateAvailable(&self) -> windows_core::Result<bool> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).IsUpdateAvailable)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| result__)
                    }
                }
                pub fn CatalogPriority(
                    &self,
                ) -> windows_core::Result<windows::Foundation::IReference<i32>> {
                    let this = &windows_core::Interface::cast::<ICatalogPackage3>(self)?;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).CatalogPriority)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .and_then(|| windows_core::Type::from_abi(result__))
                    }
                }
            }
            impl windows_core::RuntimeType for CatalogPackage {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_class::<Self, ICatalogPackage>();
            }
            unsafe impl windows_core::Interface for CatalogPackage {
                type Vtable = <ICatalogPackage as windows_core::Interface>::Vtable;
                const IID: windows_core::GUID = <ICatalogPackage as windows_core::Interface>::IID;
            }
            impl windows_core::RuntimeName for CatalogPackage {
                const NAME: &'static str = "Microsoft.Management.Deployment.CatalogPackage";
            }
            unsafe impl Send for CatalogPackage {}
            unsafe impl Sync for CatalogPackage {}
            #[repr(transparent)]
            #[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
            pub struct CompositeSearchBehavior(pub i32);
            impl CompositeSearchBehavior {
                pub const LocalCatalogs: Self = Self(0i32);
                pub const RemotePackagesFromRemoteCatalogs: Self = Self(1i32);
                pub const RemotePackagesFromAllCatalogs: Self = Self(2i32);
                pub const AllCatalogs: Self = Self(3i32);
            }
            impl windows_core::TypeKind for CompositeSearchBehavior {
                type TypeKind = windows_core::CopyType;
            }
            impl windows_core::RuntimeType for CompositeSearchBehavior {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::from_slice(
                        b"enum(Microsoft.Management.Deployment.CompositeSearchBehavior;i4)",
                    );
            }
            #[repr(transparent)]
            #[derive(Clone, Debug, Eq, PartialEq)]
            pub struct ConnectResult(windows_core::IUnknown);
            windows_core::imp::interface_hierarchy!(
                ConnectResult,
                windows_core::IUnknown,
                windows_core::IInspectable
            );
            impl ConnectResult {
                pub fn Status(&self) -> windows_core::Result<ConnectResultStatus> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).Status)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| result__)
                    }
                }
                pub fn PackageCatalog(&self) -> windows_core::Result<PackageCatalog> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).PackageCatalog)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .and_then(|| windows_core::Type::from_abi(result__))
                    }
                }
                pub fn ExtendedErrorCode(&self) -> windows_core::Result<windows_core::HRESULT> {
                    let this = &windows_core::Interface::cast::<IConnectResult2>(self)?;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).ExtendedErrorCode)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| result__)
                    }
                }
            }
            impl windows_core::RuntimeType for ConnectResult {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_class::<Self, IConnectResult>();
            }
            unsafe impl windows_core::Interface for ConnectResult {
                type Vtable = <IConnectResult as windows_core::Interface>::Vtable;
                const IID: windows_core::GUID = <IConnectResult as windows_core::Interface>::IID;
            }
            impl windows_core::RuntimeName for ConnectResult {
                const NAME: &'static str = "Microsoft.Management.Deployment.ConnectResult";
            }
            unsafe impl Send for ConnectResult {}
            unsafe impl Sync for ConnectResult {}
            #[repr(transparent)]
            #[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
            pub struct ConnectResultStatus(pub i32);
            impl ConnectResultStatus {
                pub const Ok: Self = Self(0i32);
                pub const CatalogError: Self = Self(1i32);
                pub const SourceAgreementsNotAccepted: Self = Self(2i32);
            }
            impl windows_core::TypeKind for ConnectResultStatus {
                type TypeKind = windows_core::CopyType;
            }
            impl windows_core::RuntimeType for ConnectResultStatus {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::from_slice(
                        b"enum(Microsoft.Management.Deployment.ConnectResultStatus;i4)",
                    );
            }
            #[repr(transparent)]
            #[derive(Clone, Debug, Eq, PartialEq)]
            pub struct CreateCompositePackageCatalogOptions(windows_core::IUnknown);
            windows_core::imp::interface_hierarchy!(
                CreateCompositePackageCatalogOptions,
                windows_core::IUnknown,
                windows_core::IInspectable
            );
            impl CreateCompositePackageCatalogOptions {
                pub fn new() -> windows_core::Result<Self> {
                    Self::IActivationFactory(|f| f.ActivateInstance::<Self>())
                }
                fn IActivationFactory<
                    R,
                    F: FnOnce(&windows_core::imp::IGenericFactory) -> windows_core::Result<R>,
                >(
                    callback: F,
                ) -> windows_core::Result<R> {
                    static SHARED: windows_core::imp::FactoryCache<
                        CreateCompositePackageCatalogOptions,
                        windows_core::imp::IGenericFactory,
                    > = windows_core::imp::FactoryCache::new();
                    SHARED.call(callback)
                }
                pub fn Catalogs(
                    &self,
                ) -> windows_core::Result<windows_collections::IVector<PackageCatalogReference>>
                {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).Catalogs)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .and_then(|| windows_core::Type::from_abi(result__))
                    }
                }
                pub fn CompositeSearchBehavior(
                    &self,
                ) -> windows_core::Result<CompositeSearchBehavior> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).CompositeSearchBehavior)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| result__)
                    }
                }
                pub fn SetCompositeSearchBehavior(
                    &self,
                    value: CompositeSearchBehavior,
                ) -> windows_core::Result<()> {
                    let this = self;
                    unsafe {
                        (windows_core::Interface::vtable(this).SetCompositeSearchBehavior)(
                            windows_core::Interface::as_raw(this),
                            value,
                        )
                        .ok()
                    }
                }
                pub fn InstalledScope(&self) -> windows_core::Result<PackageInstallScope> {
                    let this = &windows_core::Interface::cast::<
                        ICreateCompositePackageCatalogOptions2,
                    >(self)?;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).InstalledScope)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| result__)
                    }
                }
                pub fn SetInstalledScope(
                    &self,
                    value: PackageInstallScope,
                ) -> windows_core::Result<()> {
                    let this = &windows_core::Interface::cast::<
                        ICreateCompositePackageCatalogOptions2,
                    >(self)?;
                    unsafe {
                        (windows_core::Interface::vtable(this).SetInstalledScope)(
                            windows_core::Interface::as_raw(this),
                            value,
                        )
                        .ok()
                    }
                }
            }
            impl windows_core::RuntimeType for CreateCompositePackageCatalogOptions {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_class::<
                        Self,
                        ICreateCompositePackageCatalogOptions,
                    >();
            }
            unsafe impl windows_core::Interface for CreateCompositePackageCatalogOptions {
                type Vtable =
                    <ICreateCompositePackageCatalogOptions as windows_core::Interface>::Vtable;
                const IID: windows_core::GUID =
                    <ICreateCompositePackageCatalogOptions as windows_core::Interface>::IID;
            }
            impl windows_core::RuntimeName for CreateCompositePackageCatalogOptions {
                const NAME: &'static str =
                    "Microsoft.Management.Deployment.CreateCompositePackageCatalogOptions";
            }
            unsafe impl Send for CreateCompositePackageCatalogOptions {}
            unsafe impl Sync for CreateCompositePackageCatalogOptions {}
            #[repr(transparent)]
            #[derive(Clone, Debug, Eq, PartialEq)]
            pub struct FindPackagesOptions(windows_core::IUnknown);
            windows_core::imp::interface_hierarchy!(
                FindPackagesOptions,
                windows_core::IUnknown,
                windows_core::IInspectable
            );
            impl FindPackagesOptions {
                pub fn new() -> windows_core::Result<Self> {
                    Self::IActivationFactory(|f| f.ActivateInstance::<Self>())
                }
                fn IActivationFactory<
                    R,
                    F: FnOnce(&windows_core::imp::IGenericFactory) -> windows_core::Result<R>,
                >(
                    callback: F,
                ) -> windows_core::Result<R> {
                    static SHARED: windows_core::imp::FactoryCache<
                        FindPackagesOptions,
                        windows_core::imp::IGenericFactory,
                    > = windows_core::imp::FactoryCache::new();
                    SHARED.call(callback)
                }
                pub fn ResultLimit(&self) -> windows_core::Result<u32> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).ResultLimit)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| result__)
                    }
                }
                pub fn SetResultLimit(&self, value: u32) -> windows_core::Result<()> {
                    let this = self;
                    unsafe {
                        (windows_core::Interface::vtable(this).SetResultLimit)(
                            windows_core::Interface::as_raw(this),
                            value,
                        )
                        .ok()
                    }
                }
            }
            impl windows_core::RuntimeType for FindPackagesOptions {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_class::<Self, IFindPackagesOptions>();
            }
            unsafe impl windows_core::Interface for FindPackagesOptions {
                type Vtable = <IFindPackagesOptions as windows_core::Interface>::Vtable;
                const IID: windows_core::GUID =
                    <IFindPackagesOptions as windows_core::Interface>::IID;
            }
            impl windows_core::RuntimeName for FindPackagesOptions {
                const NAME: &'static str = "Microsoft.Management.Deployment.FindPackagesOptions";
            }
            unsafe impl Send for FindPackagesOptions {}
            unsafe impl Sync for FindPackagesOptions {}
            #[repr(transparent)]
            #[derive(Clone, Debug, Eq, PartialEq)]
            pub struct FindPackagesResult(windows_core::IUnknown);
            windows_core::imp::interface_hierarchy!(
                FindPackagesResult,
                windows_core::IUnknown,
                windows_core::IInspectable
            );
            impl FindPackagesResult {
                pub fn Status(&self) -> windows_core::Result<FindPackagesResultStatus> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).Status)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| result__)
                    }
                }
                pub fn Matches(
                    &self,
                ) -> windows_core::Result<windows_collections::IVectorView<MatchResult>>
                {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).Matches)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .and_then(|| windows_core::Type::from_abi(result__))
                    }
                }
                pub fn WasLimitExceeded(&self) -> windows_core::Result<bool> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).WasLimitExceeded)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| result__)
                    }
                }
                pub fn ExtendedErrorCode(&self) -> windows_core::Result<windows_core::HRESULT> {
                    let this = &windows_core::Interface::cast::<IFindPackagesResult2>(self)?;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).ExtendedErrorCode)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| result__)
                    }
                }
            }
            impl windows_core::RuntimeType for FindPackagesResult {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_class::<Self, IFindPackagesResult>();
            }
            unsafe impl windows_core::Interface for FindPackagesResult {
                type Vtable = <IFindPackagesResult as windows_core::Interface>::Vtable;
                const IID: windows_core::GUID =
                    <IFindPackagesResult as windows_core::Interface>::IID;
            }
            impl windows_core::RuntimeName for FindPackagesResult {
                const NAME: &'static str = "Microsoft.Management.Deployment.FindPackagesResult";
            }
            unsafe impl Send for FindPackagesResult {}
            unsafe impl Sync for FindPackagesResult {}
            #[repr(transparent)]
            #[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
            pub struct FindPackagesResultStatus(pub i32);
            impl FindPackagesResultStatus {
                pub const Ok: Self = Self(0i32);
                pub const BlockedByPolicy: Self = Self(1i32);
                pub const CatalogError: Self = Self(2i32);
                pub const InternalError: Self = Self(3i32);
                pub const InvalidOptions: Self = Self(4i32);
                pub const AuthenticationError: Self = Self(5i32);
                pub const AccessDenied: Self = Self(6i32);
            }
            impl windows_core::TypeKind for FindPackagesResultStatus {
                type TypeKind = windows_core::CopyType;
            }
            impl windows_core::RuntimeType for FindPackagesResultStatus {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::from_slice(
                        b"enum(Microsoft.Management.Deployment.FindPackagesResultStatus;i4)",
                    );
            }
            windows_core::imp::define_interface!(
                ICatalogPackage,
                ICatalogPackage_Vtbl,
                0x7aceab52_4735_53d5_8fd1_8cf7f64838dc
            );
            impl windows_core::RuntimeType for ICatalogPackage {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct ICatalogPackage_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                pub Id: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                ) -> windows_core::HRESULT,
                pub Name: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                ) -> windows_core::HRESULT,
                pub InstalledVersion: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                )
                    -> windows_core::HRESULT,
                pub AvailableVersions: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                )
                    -> windows_core::HRESULT,
                pub DefaultInstallVersion: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                )
                    -> windows_core::HRESULT,
                pub GetPackageVersionInfo: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                )
                    -> windows_core::HRESULT,
                pub IsUpdateAvailable: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut bool,
                )
                    -> windows_core::HRESULT,
            }
            windows_core::imp::define_interface!(
                ICatalogPackage2,
                ICatalogPackage2_Vtbl,
                0x814e6641_24fd_5ae0_a2e1_e0c2dc407e1c
            );
            impl windows_core::RuntimeType for ICatalogPackage2 {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct ICatalogPackage2_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                CheckInstalledStatusAsync: usize,
                CheckInstalledStatus: usize,
                CheckInstalledStatusAsync2: usize,
                CheckInstalledStatus2: usize,
            }
            windows_core::imp::define_interface!(
                ICatalogPackage3,
                ICatalogPackage3_Vtbl,
                0x80e88b39_088d_59a7_b168_0b5adff09c4d
            );
            impl windows_core::RuntimeType for ICatalogPackage3 {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct ICatalogPackage3_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                pub CatalogPriority: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                )
                    -> windows_core::HRESULT,
            }
            windows_core::imp::define_interface!(
                IConnectResult,
                IConnectResult_Vtbl,
                0x7e9bd693_9a94_5ec9_8eaf_70a8156b873d
            );
            impl windows_core::RuntimeType for IConnectResult {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct IConnectResult_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                pub Status: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut ConnectResultStatus,
                ) -> windows_core::HRESULT,
                pub PackageCatalog: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                )
                    -> windows_core::HRESULT,
            }
            windows_core::imp::define_interface!(
                IConnectResult2,
                IConnectResult2_Vtbl,
                0xabaf2609_ee22_5bb0_b1e4_a390eec631fc
            );
            impl windows_core::RuntimeType for IConnectResult2 {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct IConnectResult2_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                pub ExtendedErrorCode: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut windows_core::HRESULT,
                )
                    -> windows_core::HRESULT,
            }
            windows_core::imp::define_interface!(
                ICreateCompositePackageCatalogOptions,
                ICreateCompositePackageCatalogOptions_Vtbl,
                0x21abaa76_089d_51c5_a745_c85eefe70116
            );
            impl windows_core::RuntimeType for ICreateCompositePackageCatalogOptions {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct ICreateCompositePackageCatalogOptions_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                pub Catalogs: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                ) -> windows_core::HRESULT,
                pub CompositeSearchBehavior: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut CompositeSearchBehavior,
                )
                    -> windows_core::HRESULT,
                pub SetCompositeSearchBehavior: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    CompositeSearchBehavior,
                )
                    -> windows_core::HRESULT,
            }
            windows_core::imp::define_interface!(
                ICreateCompositePackageCatalogOptions2,
                ICreateCompositePackageCatalogOptions2_Vtbl,
                0x8c8fd1bd_8f72_5863_9495_ef2cd5bc823c
            );
            impl windows_core::RuntimeType for ICreateCompositePackageCatalogOptions2 {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct ICreateCompositePackageCatalogOptions2_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                pub InstalledScope: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut PackageInstallScope,
                )
                    -> windows_core::HRESULT,
                pub SetInstalledScope: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    PackageInstallScope,
                )
                    -> windows_core::HRESULT,
            }
            windows_core::imp::define_interface!(
                IFindPackagesOptions,
                IFindPackagesOptions_Vtbl,
                0xa5270edd_7da7_57a3_bace_f2593553561f
            );
            impl windows_core::RuntimeType for IFindPackagesOptions {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct IFindPackagesOptions_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                Selectors: usize,
                Filters: usize,
                pub ResultLimit: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut u32,
                )
                    -> windows_core::HRESULT,
                pub SetResultLimit:
                    unsafe extern "system" fn(*mut core::ffi::c_void, u32) -> windows_core::HRESULT,
            }
            windows_core::imp::define_interface!(
                IFindPackagesResult,
                IFindPackagesResult_Vtbl,
                0x8760dc7a_a46b_5511_9986_826f8b0a0941
            );
            impl windows_core::RuntimeType for IFindPackagesResult {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct IFindPackagesResult_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                pub Status: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut FindPackagesResultStatus,
                ) -> windows_core::HRESULT,
                pub Matches: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                ) -> windows_core::HRESULT,
                pub WasLimitExceeded: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut bool,
                )
                    -> windows_core::HRESULT,
            }
            windows_core::imp::define_interface!(
                IFindPackagesResult2,
                IFindPackagesResult2_Vtbl,
                0xfc45b470_7290_5a4b_925f_52b1d73fc58b
            );
            impl windows_core::RuntimeType for IFindPackagesResult2 {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct IFindPackagesResult2_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                pub ExtendedErrorCode: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut windows_core::HRESULT,
                )
                    -> windows_core::HRESULT,
            }
            windows_core::imp::define_interface!(
                IInstallOptions,
                IInstallOptions_Vtbl,
                0x6ee9db69_ab48_5e72_a474_33a924cd23b3
            );
            impl windows_core::RuntimeType for IInstallOptions {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct IInstallOptions_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                pub PackageVersionId: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                )
                    -> windows_core::HRESULT,
                pub SetPackageVersionId: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut core::ffi::c_void,
                )
                    -> windows_core::HRESULT,
                pub PreferredInstallLocation: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                )
                    -> windows_core::HRESULT,
                pub SetPreferredInstallLocation: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut core::ffi::c_void,
                )
                    -> windows_core::HRESULT,
                pub PackageInstallScope: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut PackageInstallScope,
                )
                    -> windows_core::HRESULT,
                pub SetPackageInstallScope: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    PackageInstallScope,
                )
                    -> windows_core::HRESULT,
                pub PackageInstallMode: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut PackageInstallMode,
                )
                    -> windows_core::HRESULT,
                pub SetPackageInstallMode: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    PackageInstallMode,
                )
                    -> windows_core::HRESULT,
                pub LogOutputPath: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                )
                    -> windows_core::HRESULT,
                pub SetLogOutputPath: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut core::ffi::c_void,
                )
                    -> windows_core::HRESULT,
                pub AllowHashMismatch: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut bool,
                )
                    -> windows_core::HRESULT,
                pub SetAllowHashMismatch: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    bool,
                )
                    -> windows_core::HRESULT,
                pub ReplacementInstallerArguments:
                    unsafe extern "system" fn(
                        *mut core::ffi::c_void,
                        *mut *mut core::ffi::c_void,
                    ) -> windows_core::HRESULT,
                pub SetReplacementInstallerArguments:
                    unsafe extern "system" fn(
                        *mut core::ffi::c_void,
                        *mut core::ffi::c_void,
                    ) -> windows_core::HRESULT,
                pub CorrelationData: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                )
                    -> windows_core::HRESULT,
                pub SetCorrelationData: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut core::ffi::c_void,
                )
                    -> windows_core::HRESULT,
                pub AdditionalPackageCatalogArguments:
                    unsafe extern "system" fn(
                        *mut core::ffi::c_void,
                        *mut *mut core::ffi::c_void,
                    ) -> windows_core::HRESULT,
                pub SetAdditionalPackageCatalogArguments:
                    unsafe extern "system" fn(
                        *mut core::ffi::c_void,
                        *mut core::ffi::c_void,
                    ) -> windows_core::HRESULT,
            }
            windows_core::imp::define_interface!(
                IInstallOptions2,
                IInstallOptions2_Vtbl,
                0x8ebba822_fea1_583c_9d3d_a5d88750ce62
            );
            impl windows_core::RuntimeType for IInstallOptions2 {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct IInstallOptions2_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                pub AllowedArchitectures: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                )
                    -> windows_core::HRESULT,
            }
            windows_core::imp::define_interface!(
                IInstallOptions3,
                IInstallOptions3_Vtbl,
                0x95c289ad_5c59_52cc_aa06_383274c98440
            );
            impl windows_core::RuntimeType for IInstallOptions3 {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct IInstallOptions3_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                pub AllowUpgradeToUnknownVersion:
                    unsafe extern "system" fn(
                        *mut core::ffi::c_void,
                        *mut bool,
                    ) -> windows_core::HRESULT,
                pub SetAllowUpgradeToUnknownVersion:
                    unsafe extern "system" fn(
                        *mut core::ffi::c_void,
                        bool,
                    ) -> windows_core::HRESULT,
            }
            windows_core::imp::define_interface!(
                IInstallOptions4,
                IInstallOptions4_Vtbl,
                0x50e8d7ad_c7c6_5e78_a794_83f5ef04f1b9
            );
            impl windows_core::RuntimeType for IInstallOptions4 {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct IInstallOptions4_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                pub Force: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut bool,
                ) -> windows_core::HRESULT,
                pub SetForce: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    bool,
                ) -> windows_core::HRESULT,
            }
            windows_core::imp::define_interface!(
                IInstallOptions5,
                IInstallOptions5_Vtbl,
                0xcda16279_1ebe_58e4_b976_6cc94d891dd9
            );
            impl windows_core::RuntimeType for IInstallOptions5 {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct IInstallOptions5_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                pub AdditionalInstallerArguments:
                    unsafe extern "system" fn(
                        *mut core::ffi::c_void,
                        *mut *mut core::ffi::c_void,
                    ) -> windows_core::HRESULT,
                pub SetAdditionalInstallerArguments:
                    unsafe extern "system" fn(
                        *mut core::ffi::c_void,
                        *mut core::ffi::c_void,
                    ) -> windows_core::HRESULT,
                pub AcceptPackageAgreements: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut bool,
                )
                    -> windows_core::HRESULT,
                pub SetAcceptPackageAgreements: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    bool,
                )
                    -> windows_core::HRESULT,
                pub BypassIsStoreClientBlockedPolicyCheck:
                    unsafe extern "system" fn(
                        *mut core::ffi::c_void,
                        *mut bool,
                    ) -> windows_core::HRESULT,
                pub SetBypassIsStoreClientBlockedPolicyCheck:
                    unsafe extern "system" fn(
                        *mut core::ffi::c_void,
                        bool,
                    ) -> windows_core::HRESULT,
            }
            windows_core::imp::define_interface!(
                IInstallOptions6,
                IInstallOptions6_Vtbl,
                0x0ccf6bed_ebc5_5504_97f5_7a757398fbfe
            );
            impl windows_core::RuntimeType for IInstallOptions6 {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct IInstallOptions6_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                pub SkipDependencies: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut bool,
                )
                    -> windows_core::HRESULT,
                pub SetSkipDependencies: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    bool,
                )
                    -> windows_core::HRESULT,
                pub InstallerType: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut PackageInstallerType,
                )
                    -> windows_core::HRESULT,
                pub SetInstallerType: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    PackageInstallerType,
                )
                    -> windows_core::HRESULT,
            }
            windows_core::imp::define_interface!(
                IInstallOptions7,
                IInstallOptions7_Vtbl,
                0xde8e9f42_99b0_5676_ac28_df475f77ddb2
            );
            impl windows_core::RuntimeType for IInstallOptions7 {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct IInstallOptions7_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                AuthenticationArguments: usize,
                SetAuthenticationArguments: usize,
            }
            windows_core::imp::define_interface!(
                IInstallOptions8,
                IInstallOptions8_Vtbl,
                0x573277ca_e020_5be6_8ae4_f9a9ca356971
            );
            impl windows_core::RuntimeType for IInstallOptions8 {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct IInstallOptions8_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                pub InstallDependenciesOnly: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut bool,
                )
                    -> windows_core::HRESULT,
                pub SetInstallDependenciesOnly: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    bool,
                )
                    -> windows_core::HRESULT,
            }
            windows_core::imp::define_interface!(
                IInstallResult,
                IInstallResult_Vtbl,
                0x0d00ed2d_448b_58c4_8e12_5bb808845fa5
            );
            impl windows_core::RuntimeType for IInstallResult {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct IInstallResult_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                pub CorrelationData: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                )
                    -> windows_core::HRESULT,
                pub RebootRequired: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut bool,
                )
                    -> windows_core::HRESULT,
                pub Status: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut InstallResultStatus,
                ) -> windows_core::HRESULT,
                pub ExtendedErrorCode: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut windows_core::HRESULT,
                )
                    -> windows_core::HRESULT,
            }
            windows_core::imp::define_interface!(
                IInstallResult2,
                IInstallResult2_Vtbl,
                0xa3e71b86_d480_5079_981a_60733e445adf
            );
            impl windows_core::RuntimeType for IInstallResult2 {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct IInstallResult2_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                pub InstallerErrorCode: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut u32,
                )
                    -> windows_core::HRESULT,
            }
            windows_core::imp::define_interface!(
                IMatchResult,
                IMatchResult_Vtbl,
                0x5500b7ae_25eb_5cd4_8fbb_9d1cb23b5696
            );
            impl windows_core::RuntimeType for IMatchResult {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct IMatchResult_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                pub CatalogPackage: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                )
                    -> windows_core::HRESULT,
                MatchCriteria: usize,
            }
            windows_core::imp::define_interface!(
                IPackageCatalog,
                IPackageCatalog_Vtbl,
                0x036a0492_9532_54e2_84a0_b4418e4403b4
            );
            impl windows_core::RuntimeType for IPackageCatalog {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct IPackageCatalog_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                pub IsComposite: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut bool,
                )
                    -> windows_core::HRESULT,
                pub Info: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                ) -> windows_core::HRESULT,
                pub FindPackagesAsync: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                )
                    -> windows_core::HRESULT,
                pub FindPackages: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                )
                    -> windows_core::HRESULT,
            }
            windows_core::imp::define_interface!(
                IPackageCatalogInfo,
                IPackageCatalogInfo_Vtbl,
                0xfaaaa46d_78f2_5567_b228_a7a6385eaed8
            );
            impl windows_core::RuntimeType for IPackageCatalogInfo {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct IPackageCatalogInfo_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                pub Id: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                ) -> windows_core::HRESULT,
                pub Name: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                ) -> windows_core::HRESULT,
                pub Type: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                ) -> windows_core::HRESULT,
                pub Argument: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                ) -> windows_core::HRESULT,
                pub LastUpdateTime: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut windows::Foundation::DateTime,
                )
                    -> windows_core::HRESULT,
                Origin: usize,
                TrustLevel: usize,
            }
            windows_core::imp::define_interface!(
                IPackageCatalogInfo2,
                IPackageCatalogInfo2_Vtbl,
                0xae6fb7db_40fd_52ec_bd01_86a06681afc3
            );
            impl windows_core::RuntimeType for IPackageCatalogInfo2 {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct IPackageCatalogInfo2_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                pub Explicit: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut bool,
                ) -> windows_core::HRESULT,
            }
            windows_core::imp::define_interface!(
                IPackageCatalogInfo3,
                IPackageCatalogInfo3_Vtbl,
                0x5a7fc7f4_c149_52ae_a7fc_e60b7bdde24f
            );
            impl windows_core::RuntimeType for IPackageCatalogInfo3 {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct IPackageCatalogInfo3_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                pub Priority: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut i32,
                ) -> windows_core::HRESULT,
            }
            windows_core::imp::define_interface!(
                IPackageCatalogReference,
                IPackageCatalogReference_Vtbl,
                0x84354608_3c95_55f0_8836_78ada3d2c203
            );
            impl windows_core::RuntimeType for IPackageCatalogReference {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct IPackageCatalogReference_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                pub IsComposite: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut bool,
                )
                    -> windows_core::HRESULT,
                pub Info: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                ) -> windows_core::HRESULT,
                pub ConnectAsync: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                )
                    -> windows_core::HRESULT,
                pub Connect: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                ) -> windows_core::HRESULT,
            }
            windows_core::imp::define_interface!(
                IPackageCatalogReference2,
                IPackageCatalogReference2_Vtbl,
                0x1d1d76ef_3b7d_5383_ba5e_cdb0203c5e1c
            );
            impl windows_core::RuntimeType for IPackageCatalogReference2 {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct IPackageCatalogReference2_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                pub AdditionalPackageCatalogArguments:
                    unsafe extern "system" fn(
                        *mut core::ffi::c_void,
                        *mut *mut core::ffi::c_void,
                    ) -> windows_core::HRESULT,
                pub SetAdditionalPackageCatalogArguments:
                    unsafe extern "system" fn(
                        *mut core::ffi::c_void,
                        *mut core::ffi::c_void,
                    ) -> windows_core::HRESULT,
            }
            windows_core::imp::define_interface!(
                IPackageCatalogReference3,
                IPackageCatalogReference3_Vtbl,
                0x10fd6007_da3d_529c_a917_9138aae34c2e
            );
            impl windows_core::RuntimeType for IPackageCatalogReference3 {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct IPackageCatalogReference3_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                SourceAgreements: usize,
                pub AcceptSourceAgreements: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut bool,
                )
                    -> windows_core::HRESULT,
                pub SetAcceptSourceAgreements: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    bool,
                )
                    -> windows_core::HRESULT,
            }
            windows_core::imp::define_interface!(
                IPackageCatalogReference4,
                IPackageCatalogReference4_Vtbl,
                0x12c6b72d_f7f6_501e_9cd2_dcd8b641a3aa
            );
            impl windows_core::RuntimeType for IPackageCatalogReference4 {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct IPackageCatalogReference4_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                pub PackageCatalogBackgroundUpdateInterval:
                    unsafe extern "system" fn(
                        *mut core::ffi::c_void,
                        *mut windows::Foundation::TimeSpan,
                    ) -> windows_core::HRESULT,
                pub SetPackageCatalogBackgroundUpdateInterval:
                    unsafe extern "system" fn(
                        *mut core::ffi::c_void,
                        windows::Foundation::TimeSpan,
                    ) -> windows_core::HRESULT,
            }
            windows_core::imp::define_interface!(
                IPackageCatalogReference5,
                IPackageCatalogReference5_Vtbl,
                0x4c8df888_7a5d_5e03_8431_42a667bb6a7e
            );
            impl windows_core::RuntimeType for IPackageCatalogReference5 {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct IPackageCatalogReference5_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                pub InstalledPackageInformationOnly:
                    unsafe extern "system" fn(
                        *mut core::ffi::c_void,
                        *mut bool,
                    ) -> windows_core::HRESULT,
                pub SetInstalledPackageInformationOnly:
                    unsafe extern "system" fn(
                        *mut core::ffi::c_void,
                        bool,
                    ) -> windows_core::HRESULT,
            }
            windows_core::imp::define_interface!(
                IPackageCatalogReference6,
                IPackageCatalogReference6_Vtbl,
                0x2f0d3a5f_4537_5a31_b2dd_8b5d1785390b
            );
            impl windows_core::RuntimeType for IPackageCatalogReference6 {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct IPackageCatalogReference6_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                AuthenticationArguments: usize,
                SetAuthenticationArguments: usize,
                AuthenticationInfo: usize,
            }
            windows_core::imp::define_interface!(
                IPackageCatalogReference7,
                IPackageCatalogReference7_Vtbl,
                0x14675454_4a43_5c61_aa17_89b55148a9df
            );
            impl windows_core::RuntimeType for IPackageCatalogReference7 {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct IPackageCatalogReference7_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                RefreshPackageCatalogAsync: usize,
            }
            windows_core::imp::define_interface!(
                IPackageCatalogReference8,
                IPackageCatalogReference8_Vtbl,
                0x26be71ca_a8cc_534f_8e1a_1cbe452cd243
            );
            impl windows_core::RuntimeType for IPackageCatalogReference8 {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct IPackageCatalogReference8_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                ConnectionValidationHandler: usize,
                SetConnectionValidationHandler: usize,
                pub IsConnectionValidationHandlerEnabled:
                    unsafe extern "system" fn(
                        *mut core::ffi::c_void,
                        *mut bool,
                    ) -> windows_core::HRESULT,
            }
            windows_core::imp::define_interface!(
                IPackageManager,
                IPackageManager_Vtbl,
                0xb375e3b9_f2e0_5c93_87a7_b67497f7e593
            );
            impl windows_core::RuntimeType for IPackageManager {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct IPackageManager_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                pub GetPackageCatalogs: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                )
                    -> windows_core::HRESULT,
                pub GetPredefinedPackageCatalog: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    PredefinedPackageCatalog,
                    *mut *mut core::ffi::c_void,
                )
                    -> windows_core::HRESULT,
                GetLocalPackageCatalog: usize,
                pub GetPackageCatalogByName: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                )
                    -> windows_core::HRESULT,
                pub CreateCompositePackageCatalog:
                    unsafe extern "system" fn(
                        *mut core::ffi::c_void,
                        *mut core::ffi::c_void,
                        *mut *mut core::ffi::c_void,
                    ) -> windows_core::HRESULT,
                pub InstallPackageAsync: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut core::ffi::c_void,
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                )
                    -> windows_core::HRESULT,
            }
            windows_core::imp::define_interface!(
                IPackageManager2,
                IPackageManager2_Vtbl,
                0x97836b07_3c72_507e_a46d_2f9a56e1ab0a
            );
            impl windows_core::RuntimeType for IPackageManager2 {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct IPackageManager2_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                pub GetInstallProgress: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut core::ffi::c_void,
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                )
                    -> windows_core::HRESULT,
            }
            windows_core::imp::define_interface!(
                IPackageManager3,
                IPackageManager3_Vtbl,
                0x0e93b929_7276_5932_9b3d_b401a4210d97
            );
            impl windows_core::RuntimeType for IPackageManager3 {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct IPackageManager3_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                pub UpgradePackageAsync: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut core::ffi::c_void,
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                )
                    -> windows_core::HRESULT,
                UninstallPackageAsync: usize,
                GetUninstallProgress: usize,
            }
            windows_core::imp::define_interface!(
                IPackageManager4,
                IPackageManager4_Vtbl,
                0xb5d66836_40ab_510d_b93a_ee81a5a2e2b6
            );
            impl windows_core::RuntimeType for IPackageManager4 {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct IPackageManager4_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                DownloadPackageAsync: usize,
                GetDownloadProgress: usize,
            }
            windows_core::imp::define_interface!(
                IPackageManager5,
                IPackageManager5_Vtbl,
                0x4cc8a261_a65e_5751_8892_cd9bccec50ba
            );
            impl windows_core::RuntimeType for IPackageManager5 {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct IPackageManager5_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                RepairPackageAsync: usize,
            }
            windows_core::imp::define_interface!(
                IPackageManager6,
                IPackageManager6_Vtbl,
                0xa8ca6a84_733c_5c5f_95cc_f54ac8a9c267
            );
            impl windows_core::RuntimeType for IPackageManager6 {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct IPackageManager6_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                AddPackageCatalogAsync: usize,
                RemovePackageCatalogAsync: usize,
            }
            windows_core::imp::define_interface!(
                IPackageManager7,
                IPackageManager7_Vtbl,
                0x90eefb2d_222a_550a_8b52_31095ef7ce0a
            );
            impl windows_core::RuntimeType for IPackageManager7 {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct IPackageManager7_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                pub Version: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                ) -> windows_core::HRESULT,
            }
            windows_core::imp::define_interface!(
                IPackageManager8,
                IPackageManager8_Vtbl,
                0xf9585ecc_2647_59ad_b2d9_5a3ba0c57597
            );
            impl windows_core::RuntimeType for IPackageManager8 {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct IPackageManager8_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                EditPackageCatalog: usize,
            }
            windows_core::imp::define_interface!(
                IPackageVersionId,
                IPackageVersionId_Vtbl,
                0x75a4b385_ee41_5607_a6c3_eb4dcb348093
            );
            impl windows_core::RuntimeType for IPackageVersionId {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct IPackageVersionId_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                pub PackageCatalogId: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                )
                    -> windows_core::HRESULT,
                pub Version: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                ) -> windows_core::HRESULT,
                pub Channel: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                ) -> windows_core::HRESULT,
            }
            windows_core::imp::define_interface!(
                IPackageVersionInfo,
                IPackageVersionInfo_Vtbl,
                0x13202ae0_8f11_58dd_a91c_917df75c6dc0
            );
            impl windows_core::RuntimeType for IPackageVersionInfo {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct IPackageVersionInfo_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                pub GetMetadata: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    PackageVersionMetadataField,
                    *mut *mut core::ffi::c_void,
                )
                    -> windows_core::HRESULT,
                pub Id: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                ) -> windows_core::HRESULT,
                pub DisplayName: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                )
                    -> windows_core::HRESULT,
                pub Version: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                ) -> windows_core::HRESULT,
                pub Channel: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                ) -> windows_core::HRESULT,
                pub PackageFamilyNames: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                )
                    -> windows_core::HRESULT,
                pub ProductCodes: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                )
                    -> windows_core::HRESULT,
                pub PackageCatalog: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                )
                    -> windows_core::HRESULT,
            }
            windows_core::imp::define_interface!(
                IPackageVersionInfo2,
                IPackageVersionInfo2_Vtbl,
                0x69be5693_63b7_52d5_a66d_c3fc132c1c9b
            );
            impl windows_core::RuntimeType for IPackageVersionInfo2 {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct IPackageVersionInfo2_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                CompareToVersion: usize,
            }
            windows_core::imp::define_interface!(
                IPackageVersionInfo3,
                IPackageVersionInfo3_Vtbl,
                0x9eeb5f0f_0c2d_5f4f_b097_e4e8ac4033f9
            );
            impl windows_core::RuntimeType for IPackageVersionInfo3 {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct IPackageVersionInfo3_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                pub HasApplicableInstaller: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut core::ffi::c_void,
                    *mut bool,
                )
                    -> windows_core::HRESULT,
                pub Publisher: unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *mut *mut core::ffi::c_void,
                ) -> windows_core::HRESULT,
            }
            windows_core::imp::define_interface!(
                IPackageVersionInfo4,
                IPackageVersionInfo4_Vtbl,
                0x80a48d20_594b_576a_b40e_4188ea373198
            );
            impl windows_core::RuntimeType for IPackageVersionInfo4 {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_interface::<Self>();
            }
            #[repr(C)]
            #[doc(hidden)]
            pub struct IPackageVersionInfo4_Vtbl {
                pub base__: windows_core::IInspectable_Vtbl,
                GetCatalogPackageMetadata: usize,
                GetCatalogPackageMetadata2: usize,
                GetApplicableInstaller: usize,
            }
            #[repr(transparent)]
            #[derive(Clone, Debug, Eq, PartialEq)]
            pub struct InstallOptions(windows_core::IUnknown);
            windows_core::imp::interface_hierarchy!(
                InstallOptions,
                windows_core::IUnknown,
                windows_core::IInspectable
            );
            impl InstallOptions {
                pub fn new() -> windows_core::Result<Self> {
                    Self::IActivationFactory(|f| f.ActivateInstance::<Self>())
                }
                fn IActivationFactory<
                    R,
                    F: FnOnce(&windows_core::imp::IGenericFactory) -> windows_core::Result<R>,
                >(
                    callback: F,
                ) -> windows_core::Result<R> {
                    static SHARED: windows_core::imp::FactoryCache<
                        InstallOptions,
                        windows_core::imp::IGenericFactory,
                    > = windows_core::imp::FactoryCache::new();
                    SHARED.call(callback)
                }
                pub fn PackageVersionId(&self) -> windows_core::Result<PackageVersionId> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).PackageVersionId)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .and_then(|| windows_core::Type::from_abi(result__))
                    }
                }
                pub fn SetPackageVersionId<P0>(&self, value: P0) -> windows_core::Result<()>
                where
                    P0: windows_core::Param<PackageVersionId>,
                {
                    let this = self;
                    unsafe {
                        (windows_core::Interface::vtable(this).SetPackageVersionId)(
                            windows_core::Interface::as_raw(this),
                            value.param().abi(),
                        )
                        .ok()
                    }
                }
                pub fn PreferredInstallLocation(
                    &self,
                ) -> windows_core::Result<windows_core::HSTRING> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).PreferredInstallLocation)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| core::mem::transmute(result__))
                    }
                }
                pub fn SetPreferredInstallLocation(
                    &self,
                    value: &windows_core::HSTRING,
                ) -> windows_core::Result<()> {
                    let this = self;
                    unsafe {
                        (windows_core::Interface::vtable(this).SetPreferredInstallLocation)(
                            windows_core::Interface::as_raw(this),
                            core::mem::transmute_copy(value),
                        )
                        .ok()
                    }
                }
                pub fn PackageInstallScope(&self) -> windows_core::Result<PackageInstallScope> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).PackageInstallScope)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| result__)
                    }
                }
                pub fn SetPackageInstallScope(
                    &self,
                    value: PackageInstallScope,
                ) -> windows_core::Result<()> {
                    let this = self;
                    unsafe {
                        (windows_core::Interface::vtable(this).SetPackageInstallScope)(
                            windows_core::Interface::as_raw(this),
                            value,
                        )
                        .ok()
                    }
                }
                pub fn PackageInstallMode(&self) -> windows_core::Result<PackageInstallMode> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).PackageInstallMode)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| result__)
                    }
                }
                pub fn SetPackageInstallMode(
                    &self,
                    value: PackageInstallMode,
                ) -> windows_core::Result<()> {
                    let this = self;
                    unsafe {
                        (windows_core::Interface::vtable(this).SetPackageInstallMode)(
                            windows_core::Interface::as_raw(this),
                            value,
                        )
                        .ok()
                    }
                }
                pub fn LogOutputPath(&self) -> windows_core::Result<windows_core::HSTRING> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).LogOutputPath)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| core::mem::transmute(result__))
                    }
                }
                pub fn SetLogOutputPath(
                    &self,
                    value: &windows_core::HSTRING,
                ) -> windows_core::Result<()> {
                    let this = self;
                    unsafe {
                        (windows_core::Interface::vtable(this).SetLogOutputPath)(
                            windows_core::Interface::as_raw(this),
                            core::mem::transmute_copy(value),
                        )
                        .ok()
                    }
                }
                pub fn AllowHashMismatch(&self) -> windows_core::Result<bool> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).AllowHashMismatch)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| result__)
                    }
                }
                pub fn SetAllowHashMismatch(&self, value: bool) -> windows_core::Result<()> {
                    let this = self;
                    unsafe {
                        (windows_core::Interface::vtable(this).SetAllowHashMismatch)(
                            windows_core::Interface::as_raw(this),
                            value,
                        )
                        .ok()
                    }
                }
                pub fn ReplacementInstallerArguments(
                    &self,
                ) -> windows_core::Result<windows_core::HSTRING> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).ReplacementInstallerArguments)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| core::mem::transmute(result__))
                    }
                }
                pub fn SetReplacementInstallerArguments(
                    &self,
                    value: &windows_core::HSTRING,
                ) -> windows_core::Result<()> {
                    let this = self;
                    unsafe {
                        (windows_core::Interface::vtable(this).SetReplacementInstallerArguments)(
                            windows_core::Interface::as_raw(this),
                            core::mem::transmute_copy(value),
                        )
                        .ok()
                    }
                }
                pub fn CorrelationData(&self) -> windows_core::Result<windows_core::HSTRING> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).CorrelationData)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| core::mem::transmute(result__))
                    }
                }
                pub fn SetCorrelationData(
                    &self,
                    value: &windows_core::HSTRING,
                ) -> windows_core::Result<()> {
                    let this = self;
                    unsafe {
                        (windows_core::Interface::vtable(this).SetCorrelationData)(
                            windows_core::Interface::as_raw(this),
                            core::mem::transmute_copy(value),
                        )
                        .ok()
                    }
                }
                pub fn AdditionalPackageCatalogArguments(
                    &self,
                ) -> windows_core::Result<windows_core::HSTRING> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).AdditionalPackageCatalogArguments)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| core::mem::transmute(result__))
                    }
                }
                pub fn SetAdditionalPackageCatalogArguments(
                    &self,
                    value: &windows_core::HSTRING,
                ) -> windows_core::Result<()> {
                    let this = self;
                    unsafe {
                        ( windows_core::Interface::vtable ( this ) . SetAdditionalPackageCatalogArguments ) ( windows_core::Interface::as_raw ( this ) , core::mem::transmute_copy ( value ) , ) . ok ( )
                    }
                }
                pub fn AllowedArchitectures(
                    &self,
                ) -> windows_core::Result<
                    windows_collections::IVector<windows::System::ProcessorArchitecture>,
                > {
                    let this = &windows_core::Interface::cast::<IInstallOptions2>(self)?;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).AllowedArchitectures)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .and_then(|| windows_core::Type::from_abi(result__))
                    }
                }
                pub fn AllowUpgradeToUnknownVersion(&self) -> windows_core::Result<bool> {
                    let this = &windows_core::Interface::cast::<IInstallOptions3>(self)?;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).AllowUpgradeToUnknownVersion)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| result__)
                    }
                }
                pub fn SetAllowUpgradeToUnknownVersion(
                    &self,
                    value: bool,
                ) -> windows_core::Result<()> {
                    let this = &windows_core::Interface::cast::<IInstallOptions3>(self)?;
                    unsafe {
                        (windows_core::Interface::vtable(this).SetAllowUpgradeToUnknownVersion)(
                            windows_core::Interface::as_raw(this),
                            value,
                        )
                        .ok()
                    }
                }
                pub fn Force(&self) -> windows_core::Result<bool> {
                    let this = &windows_core::Interface::cast::<IInstallOptions4>(self)?;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).Force)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| result__)
                    }
                }
                pub fn SetForce(&self, value: bool) -> windows_core::Result<()> {
                    let this = &windows_core::Interface::cast::<IInstallOptions4>(self)?;
                    unsafe {
                        (windows_core::Interface::vtable(this).SetForce)(
                            windows_core::Interface::as_raw(this),
                            value,
                        )
                        .ok()
                    }
                }
                pub fn AdditionalInstallerArguments(
                    &self,
                ) -> windows_core::Result<windows_core::HSTRING> {
                    let this = &windows_core::Interface::cast::<IInstallOptions5>(self)?;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).AdditionalInstallerArguments)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| core::mem::transmute(result__))
                    }
                }
                pub fn SetAdditionalInstallerArguments(
                    &self,
                    value: &windows_core::HSTRING,
                ) -> windows_core::Result<()> {
                    let this = &windows_core::Interface::cast::<IInstallOptions5>(self)?;
                    unsafe {
                        (windows_core::Interface::vtable(this).SetAdditionalInstallerArguments)(
                            windows_core::Interface::as_raw(this),
                            core::mem::transmute_copy(value),
                        )
                        .ok()
                    }
                }
                pub fn AcceptPackageAgreements(&self) -> windows_core::Result<bool> {
                    let this = &windows_core::Interface::cast::<IInstallOptions5>(self)?;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).AcceptPackageAgreements)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| result__)
                    }
                }
                pub fn SetAcceptPackageAgreements(&self, value: bool) -> windows_core::Result<()> {
                    let this = &windows_core::Interface::cast::<IInstallOptions5>(self)?;
                    unsafe {
                        (windows_core::Interface::vtable(this).SetAcceptPackageAgreements)(
                            windows_core::Interface::as_raw(this),
                            value,
                        )
                        .ok()
                    }
                }
                pub fn BypassIsStoreClientBlockedPolicyCheck(&self) -> windows_core::Result<bool> {
                    let this = &windows_core::Interface::cast::<IInstallOptions5>(self)?;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this)
                            .BypassIsStoreClientBlockedPolicyCheck)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| result__)
                    }
                }
                pub fn SetBypassIsStoreClientBlockedPolicyCheck(
                    &self,
                    value: bool,
                ) -> windows_core::Result<()> {
                    let this = &windows_core::Interface::cast::<IInstallOptions5>(self)?;
                    unsafe {
                        (windows_core::Interface::vtable(this)
                            .SetBypassIsStoreClientBlockedPolicyCheck)(
                            windows_core::Interface::as_raw(this),
                            value,
                        )
                        .ok()
                    }
                }
                pub fn SkipDependencies(&self) -> windows_core::Result<bool> {
                    let this = &windows_core::Interface::cast::<IInstallOptions6>(self)?;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).SkipDependencies)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| result__)
                    }
                }
                pub fn SetSkipDependencies(&self, value: bool) -> windows_core::Result<()> {
                    let this = &windows_core::Interface::cast::<IInstallOptions6>(self)?;
                    unsafe {
                        (windows_core::Interface::vtable(this).SetSkipDependencies)(
                            windows_core::Interface::as_raw(this),
                            value,
                        )
                        .ok()
                    }
                }
                pub fn InstallerType(&self) -> windows_core::Result<PackageInstallerType> {
                    let this = &windows_core::Interface::cast::<IInstallOptions6>(self)?;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).InstallerType)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| result__)
                    }
                }
                pub fn SetInstallerType(
                    &self,
                    value: PackageInstallerType,
                ) -> windows_core::Result<()> {
                    let this = &windows_core::Interface::cast::<IInstallOptions6>(self)?;
                    unsafe {
                        (windows_core::Interface::vtable(this).SetInstallerType)(
                            windows_core::Interface::as_raw(this),
                            value,
                        )
                        .ok()
                    }
                }
                pub fn InstallDependenciesOnly(&self) -> windows_core::Result<bool> {
                    let this = &windows_core::Interface::cast::<IInstallOptions8>(self)?;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).InstallDependenciesOnly)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| result__)
                    }
                }
                pub fn SetInstallDependenciesOnly(&self, value: bool) -> windows_core::Result<()> {
                    let this = &windows_core::Interface::cast::<IInstallOptions8>(self)?;
                    unsafe {
                        (windows_core::Interface::vtable(this).SetInstallDependenciesOnly)(
                            windows_core::Interface::as_raw(this),
                            value,
                        )
                        .ok()
                    }
                }
            }
            impl windows_core::RuntimeType for InstallOptions {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_class::<Self, IInstallOptions>();
            }
            unsafe impl windows_core::Interface for InstallOptions {
                type Vtable = <IInstallOptions as windows_core::Interface>::Vtable;
                const IID: windows_core::GUID = <IInstallOptions as windows_core::Interface>::IID;
            }
            impl windows_core::RuntimeName for InstallOptions {
                const NAME: &'static str = "Microsoft.Management.Deployment.InstallOptions";
            }
            unsafe impl Send for InstallOptions {}
            unsafe impl Sync for InstallOptions {}
            #[repr(C)]
            #[derive(Clone, Copy, Debug, Default, PartialEq)]
            pub struct InstallProgress {
                pub State: PackageInstallProgressState,
                pub BytesDownloaded: u64,
                pub BytesRequired: u64,
                pub DownloadProgress: f64,
                pub InstallationProgress: f64,
            }
            impl windows_core::TypeKind for InstallProgress {
                type TypeKind = windows_core::CopyType;
            }
            impl windows_core::RuntimeType for InstallProgress {
                const SIGNATURE :windows_core::imp::ConstBuffer = windows_core::imp::ConstBuffer::from_slice ( b"struct(Microsoft.Management.Deployment.InstallProgress;enum(Microsoft.Management.Deployment.PackageInstallProgressState;i4);u8;u8;f8;f8)" ) ;
            }
            #[repr(transparent)]
            #[derive(Clone, Debug, Eq, PartialEq)]
            pub struct InstallResult(windows_core::IUnknown);
            windows_core::imp::interface_hierarchy!(
                InstallResult,
                windows_core::IUnknown,
                windows_core::IInspectable
            );
            impl InstallResult {
                pub fn CorrelationData(&self) -> windows_core::Result<windows_core::HSTRING> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).CorrelationData)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| core::mem::transmute(result__))
                    }
                }
                pub fn RebootRequired(&self) -> windows_core::Result<bool> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).RebootRequired)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| result__)
                    }
                }
                pub fn Status(&self) -> windows_core::Result<InstallResultStatus> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).Status)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| result__)
                    }
                }
                pub fn ExtendedErrorCode(&self) -> windows_core::Result<windows_core::HRESULT> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).ExtendedErrorCode)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| result__)
                    }
                }
                pub fn InstallerErrorCode(&self) -> windows_core::Result<u32> {
                    let this = &windows_core::Interface::cast::<IInstallResult2>(self)?;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).InstallerErrorCode)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| result__)
                    }
                }
            }
            impl windows_core::RuntimeType for InstallResult {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_class::<Self, IInstallResult>();
            }
            unsafe impl windows_core::Interface for InstallResult {
                type Vtable = <IInstallResult as windows_core::Interface>::Vtable;
                const IID: windows_core::GUID = <IInstallResult as windows_core::Interface>::IID;
            }
            impl windows_core::RuntimeName for InstallResult {
                const NAME: &'static str = "Microsoft.Management.Deployment.InstallResult";
            }
            unsafe impl Send for InstallResult {}
            unsafe impl Sync for InstallResult {}
            #[repr(transparent)]
            #[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
            pub struct InstallResultStatus(pub i32);
            impl InstallResultStatus {
                pub const Ok: Self = Self(0i32);
                pub const BlockedByPolicy: Self = Self(1i32);
                pub const CatalogError: Self = Self(2i32);
                pub const InternalError: Self = Self(3i32);
                pub const InvalidOptions: Self = Self(4i32);
                pub const DownloadError: Self = Self(5i32);
                pub const InstallError: Self = Self(6i32);
                pub const ManifestError: Self = Self(7i32);
                pub const NoApplicableInstallers: Self = Self(8i32);
                pub const NoApplicableUpgrade: Self = Self(9i32);
                pub const PackageAgreementsNotAccepted: Self = Self(10i32);
            }
            impl windows_core::TypeKind for InstallResultStatus {
                type TypeKind = windows_core::CopyType;
            }
            impl windows_core::RuntimeType for InstallResultStatus {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::from_slice(
                        b"enum(Microsoft.Management.Deployment.InstallResultStatus;i4)",
                    );
            }
            #[repr(transparent)]
            #[derive(Clone, Debug, Eq, PartialEq)]
            pub struct MatchResult(windows_core::IUnknown);
            windows_core::imp::interface_hierarchy!(
                MatchResult,
                windows_core::IUnknown,
                windows_core::IInspectable
            );
            impl MatchResult {
                pub fn CatalogPackage(&self) -> windows_core::Result<CatalogPackage> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).CatalogPackage)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .and_then(|| windows_core::Type::from_abi(result__))
                    }
                }
            }
            impl windows_core::RuntimeType for MatchResult {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_class::<Self, IMatchResult>();
            }
            unsafe impl windows_core::Interface for MatchResult {
                type Vtable = <IMatchResult as windows_core::Interface>::Vtable;
                const IID: windows_core::GUID = <IMatchResult as windows_core::Interface>::IID;
            }
            impl windows_core::RuntimeName for MatchResult {
                const NAME: &'static str = "Microsoft.Management.Deployment.MatchResult";
            }
            unsafe impl Send for MatchResult {}
            unsafe impl Sync for MatchResult {}
            #[repr(transparent)]
            #[derive(Clone, Debug, Eq, PartialEq)]
            pub struct PackageCatalog(windows_core::IUnknown);
            windows_core::imp::interface_hierarchy!(
                PackageCatalog,
                windows_core::IUnknown,
                windows_core::IInspectable
            );
            impl PackageCatalog {
                pub fn IsComposite(&self) -> windows_core::Result<bool> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).IsComposite)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| result__)
                    }
                }
                pub fn Info(&self) -> windows_core::Result<PackageCatalogInfo> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).Info)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .and_then(|| windows_core::Type::from_abi(result__))
                    }
                }
                pub fn FindPackagesAsync<P0>(
                    &self,
                    options: P0,
                ) -> windows_core::Result<windows_future::IAsyncOperation<FindPackagesResult>>
                where
                    P0: windows_core::Param<FindPackagesOptions>,
                {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).FindPackagesAsync)(
                            windows_core::Interface::as_raw(this),
                            options.param().abi(),
                            &mut result__,
                        )
                        .and_then(|| windows_core::Type::from_abi(result__))
                    }
                }
                pub fn FindPackages<P0>(
                    &self,
                    options: P0,
                ) -> windows_core::Result<FindPackagesResult>
                where
                    P0: windows_core::Param<FindPackagesOptions>,
                {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).FindPackages)(
                            windows_core::Interface::as_raw(this),
                            options.param().abi(),
                            &mut result__,
                        )
                        .and_then(|| windows_core::Type::from_abi(result__))
                    }
                }
            }
            impl windows_core::RuntimeType for PackageCatalog {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_class::<Self, IPackageCatalog>();
            }
            unsafe impl windows_core::Interface for PackageCatalog {
                type Vtable = <IPackageCatalog as windows_core::Interface>::Vtable;
                const IID: windows_core::GUID = <IPackageCatalog as windows_core::Interface>::IID;
            }
            impl windows_core::RuntimeName for PackageCatalog {
                const NAME: &'static str = "Microsoft.Management.Deployment.PackageCatalog";
            }
            unsafe impl Send for PackageCatalog {}
            unsafe impl Sync for PackageCatalog {}
            #[repr(transparent)]
            #[derive(Clone, Debug, Eq, PartialEq)]
            pub struct PackageCatalogInfo(windows_core::IUnknown);
            windows_core::imp::interface_hierarchy!(
                PackageCatalogInfo,
                windows_core::IUnknown,
                windows_core::IInspectable
            );
            impl PackageCatalogInfo {
                pub fn Id(&self) -> windows_core::Result<windows_core::HSTRING> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).Id)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| core::mem::transmute(result__))
                    }
                }
                pub fn Name(&self) -> windows_core::Result<windows_core::HSTRING> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).Name)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| core::mem::transmute(result__))
                    }
                }
                pub fn Type(&self) -> windows_core::Result<windows_core::HSTRING> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).Type)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| core::mem::transmute(result__))
                    }
                }
                pub fn Argument(&self) -> windows_core::Result<windows_core::HSTRING> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).Argument)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| core::mem::transmute(result__))
                    }
                }
                pub fn LastUpdateTime(
                    &self,
                ) -> windows_core::Result<windows::Foundation::DateTime> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).LastUpdateTime)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| result__)
                    }
                }
                pub fn Explicit(&self) -> windows_core::Result<bool> {
                    let this = &windows_core::Interface::cast::<IPackageCatalogInfo2>(self)?;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).Explicit)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| result__)
                    }
                }
                pub fn Priority(&self) -> windows_core::Result<i32> {
                    let this = &windows_core::Interface::cast::<IPackageCatalogInfo3>(self)?;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).Priority)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| result__)
                    }
                }
            }
            impl windows_core::RuntimeType for PackageCatalogInfo {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_class::<Self, IPackageCatalogInfo>();
            }
            unsafe impl windows_core::Interface for PackageCatalogInfo {
                type Vtable = <IPackageCatalogInfo as windows_core::Interface>::Vtable;
                const IID: windows_core::GUID =
                    <IPackageCatalogInfo as windows_core::Interface>::IID;
            }
            impl windows_core::RuntimeName for PackageCatalogInfo {
                const NAME: &'static str = "Microsoft.Management.Deployment.PackageCatalogInfo";
            }
            unsafe impl Send for PackageCatalogInfo {}
            unsafe impl Sync for PackageCatalogInfo {}
            #[repr(transparent)]
            #[derive(Clone, Debug, Eq, PartialEq)]
            pub struct PackageCatalogReference(windows_core::IUnknown);
            windows_core::imp::interface_hierarchy!(
                PackageCatalogReference,
                windows_core::IUnknown,
                windows_core::IInspectable
            );
            impl PackageCatalogReference {
                pub fn IsComposite(&self) -> windows_core::Result<bool> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).IsComposite)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| result__)
                    }
                }
                pub fn Info(&self) -> windows_core::Result<PackageCatalogInfo> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).Info)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .and_then(|| windows_core::Type::from_abi(result__))
                    }
                }
                pub fn ConnectAsync(
                    &self,
                ) -> windows_core::Result<windows_future::IAsyncOperation<ConnectResult>>
                {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).ConnectAsync)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .and_then(|| windows_core::Type::from_abi(result__))
                    }
                }
                pub fn Connect(&self) -> windows_core::Result<ConnectResult> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).Connect)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .and_then(|| windows_core::Type::from_abi(result__))
                    }
                }
                pub fn AdditionalPackageCatalogArguments(
                    &self,
                ) -> windows_core::Result<windows_core::HSTRING> {
                    let this = &windows_core::Interface::cast::<IPackageCatalogReference2>(self)?;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).AdditionalPackageCatalogArguments)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| core::mem::transmute(result__))
                    }
                }
                pub fn SetAdditionalPackageCatalogArguments(
                    &self,
                    value: &windows_core::HSTRING,
                ) -> windows_core::Result<()> {
                    let this = &windows_core::Interface::cast::<IPackageCatalogReference2>(self)?;
                    unsafe {
                        ( windows_core::Interface::vtable ( this ) . SetAdditionalPackageCatalogArguments ) ( windows_core::Interface::as_raw ( this ) , core::mem::transmute_copy ( value ) , ) . ok ( )
                    }
                }
                pub fn AcceptSourceAgreements(&self) -> windows_core::Result<bool> {
                    let this = &windows_core::Interface::cast::<IPackageCatalogReference3>(self)?;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).AcceptSourceAgreements)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| result__)
                    }
                }
                pub fn SetAcceptSourceAgreements(&self, value: bool) -> windows_core::Result<()> {
                    let this = &windows_core::Interface::cast::<IPackageCatalogReference3>(self)?;
                    unsafe {
                        (windows_core::Interface::vtable(this).SetAcceptSourceAgreements)(
                            windows_core::Interface::as_raw(this),
                            value,
                        )
                        .ok()
                    }
                }
                pub fn PackageCatalogBackgroundUpdateInterval(
                    &self,
                ) -> windows_core::Result<windows::Foundation::TimeSpan> {
                    let this = &windows_core::Interface::cast::<IPackageCatalogReference4>(self)?;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this)
                            .PackageCatalogBackgroundUpdateInterval)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| result__)
                    }
                }
                pub fn SetPackageCatalogBackgroundUpdateInterval(
                    &self,
                    value: windows::Foundation::TimeSpan,
                ) -> windows_core::Result<()> {
                    let this = &windows_core::Interface::cast::<IPackageCatalogReference4>(self)?;
                    unsafe {
                        (windows_core::Interface::vtable(this)
                            .SetPackageCatalogBackgroundUpdateInterval)(
                            windows_core::Interface::as_raw(this),
                            value,
                        )
                        .ok()
                    }
                }
                pub fn InstalledPackageInformationOnly(&self) -> windows_core::Result<bool> {
                    let this = &windows_core::Interface::cast::<IPackageCatalogReference5>(self)?;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).InstalledPackageInformationOnly)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| result__)
                    }
                }
                pub fn SetInstalledPackageInformationOnly(
                    &self,
                    value: bool,
                ) -> windows_core::Result<()> {
                    let this = &windows_core::Interface::cast::<IPackageCatalogReference5>(self)?;
                    unsafe {
                        (windows_core::Interface::vtable(this).SetInstalledPackageInformationOnly)(
                            windows_core::Interface::as_raw(this),
                            value,
                        )
                        .ok()
                    }
                }
                pub fn IsConnectionValidationHandlerEnabled(&self) -> windows_core::Result<bool> {
                    let this = &windows_core::Interface::cast::<IPackageCatalogReference8>(self)?;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        ( windows_core::Interface::vtable ( this ) . IsConnectionValidationHandlerEnabled ) ( windows_core::Interface::as_raw ( this ) , & mut result__ ) . map ( || result__ )
                    }
                }
            }
            impl windows_core::RuntimeType for PackageCatalogReference {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_class::<Self, IPackageCatalogReference>();
            }
            unsafe impl windows_core::Interface for PackageCatalogReference {
                type Vtable = <IPackageCatalogReference as windows_core::Interface>::Vtable;
                const IID: windows_core::GUID =
                    <IPackageCatalogReference as windows_core::Interface>::IID;
            }
            impl windows_core::RuntimeName for PackageCatalogReference {
                const NAME: &'static str =
                    "Microsoft.Management.Deployment.PackageCatalogReference";
            }
            unsafe impl Send for PackageCatalogReference {}
            unsafe impl Sync for PackageCatalogReference {}
            #[repr(transparent)]
            #[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
            pub struct PackageInstallMode(pub i32);
            impl PackageInstallMode {
                pub const Default: Self = Self(0i32);
                pub const Silent: Self = Self(1i32);
                pub const Interactive: Self = Self(2i32);
            }
            impl windows_core::TypeKind for PackageInstallMode {
                type TypeKind = windows_core::CopyType;
            }
            impl windows_core::RuntimeType for PackageInstallMode {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::from_slice(
                        b"enum(Microsoft.Management.Deployment.PackageInstallMode;i4)",
                    );
            }
            #[repr(transparent)]
            #[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
            pub struct PackageInstallProgressState(pub i32);
            impl PackageInstallProgressState {
                pub const Queued: Self = Self(0i32);
                pub const Downloading: Self = Self(1i32);
                pub const Installing: Self = Self(2i32);
                pub const PostInstall: Self = Self(3i32);
                pub const Finished: Self = Self(4i32);
            }
            impl windows_core::TypeKind for PackageInstallProgressState {
                type TypeKind = windows_core::CopyType;
            }
            impl windows_core::RuntimeType for PackageInstallProgressState {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::from_slice(
                        b"enum(Microsoft.Management.Deployment.PackageInstallProgressState;i4)",
                    );
            }
            #[repr(transparent)]
            #[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
            pub struct PackageInstallScope(pub i32);
            impl PackageInstallScope {
                pub const Any: Self = Self(0i32);
                pub const User: Self = Self(1i32);
                pub const System: Self = Self(2i32);
                pub const UserOrUnknown: Self = Self(3i32);
                pub const SystemOrUnknown: Self = Self(4i32);
            }
            impl windows_core::TypeKind for PackageInstallScope {
                type TypeKind = windows_core::CopyType;
            }
            impl windows_core::RuntimeType for PackageInstallScope {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::from_slice(
                        b"enum(Microsoft.Management.Deployment.PackageInstallScope;i4)",
                    );
            }
            #[repr(transparent)]
            #[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
            pub struct PackageInstallerType(pub i32);
            impl PackageInstallerType {
                pub const Unknown: Self = Self(0i32);
                pub const Inno: Self = Self(1i32);
                pub const Wix: Self = Self(2i32);
                pub const Msi: Self = Self(3i32);
                pub const Nullsoft: Self = Self(4i32);
                pub const Zip: Self = Self(5i32);
                pub const Msix: Self = Self(6i32);
                pub const Exe: Self = Self(7i32);
                pub const Burn: Self = Self(8i32);
                pub const MSStore: Self = Self(9i32);
                pub const Portable: Self = Self(10i32);
                pub const Font: Self = Self(11i32);
            }
            impl windows_core::TypeKind for PackageInstallerType {
                type TypeKind = windows_core::CopyType;
            }
            impl windows_core::RuntimeType for PackageInstallerType {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::from_slice(
                        b"enum(Microsoft.Management.Deployment.PackageInstallerType;i4)",
                    );
            }
            #[repr(transparent)]
            #[derive(Clone, Debug, Eq, PartialEq)]
            pub struct PackageManager(windows_core::IUnknown);
            windows_core::imp::interface_hierarchy!(
                PackageManager,
                windows_core::IUnknown,
                windows_core::IInspectable
            );
            impl PackageManager {
                pub fn new() -> windows_core::Result<Self> {
                    Self::IActivationFactory(|f| f.ActivateInstance::<Self>())
                }
                fn IActivationFactory<
                    R,
                    F: FnOnce(&windows_core::imp::IGenericFactory) -> windows_core::Result<R>,
                >(
                    callback: F,
                ) -> windows_core::Result<R> {
                    static SHARED: windows_core::imp::FactoryCache<
                        PackageManager,
                        windows_core::imp::IGenericFactory,
                    > = windows_core::imp::FactoryCache::new();
                    SHARED.call(callback)
                }
                pub fn GetPackageCatalogs(
                    &self,
                ) -> windows_core::Result<windows_collections::IVectorView<PackageCatalogReference>>
                {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).GetPackageCatalogs)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .and_then(|| windows_core::Type::from_abi(result__))
                    }
                }
                pub fn GetPredefinedPackageCatalog(
                    &self,
                    predefinedpackagecatalog: PredefinedPackageCatalog,
                ) -> windows_core::Result<PackageCatalogReference> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).GetPredefinedPackageCatalog)(
                            windows_core::Interface::as_raw(this),
                            predefinedpackagecatalog,
                            &mut result__,
                        )
                        .and_then(|| windows_core::Type::from_abi(result__))
                    }
                }
                pub fn GetPackageCatalogByName(
                    &self,
                    catalogname: &windows_core::HSTRING,
                ) -> windows_core::Result<PackageCatalogReference> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).GetPackageCatalogByName)(
                            windows_core::Interface::as_raw(this),
                            core::mem::transmute_copy(catalogname),
                            &mut result__,
                        )
                        .and_then(|| windows_core::Type::from_abi(result__))
                    }
                }
                pub fn CreateCompositePackageCatalog<P0>(
                    &self,
                    options: P0,
                ) -> windows_core::Result<PackageCatalogReference>
                where
                    P0: windows_core::Param<CreateCompositePackageCatalogOptions>,
                {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).CreateCompositePackageCatalog)(
                            windows_core::Interface::as_raw(this),
                            options.param().abi(),
                            &mut result__,
                        )
                        .and_then(|| windows_core::Type::from_abi(result__))
                    }
                }
                pub fn InstallPackageAsync<P0, P1>(
                    &self,
                    package: P0,
                    options: P1,
                ) -> windows_core::Result<
                    windows_future::IAsyncOperationWithProgress<InstallResult, InstallProgress>,
                >
                where
                    P0: windows_core::Param<CatalogPackage>,
                    P1: windows_core::Param<InstallOptions>,
                {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).InstallPackageAsync)(
                            windows_core::Interface::as_raw(this),
                            package.param().abi(),
                            options.param().abi(),
                            &mut result__,
                        )
                        .and_then(|| windows_core::Type::from_abi(result__))
                    }
                }
                pub fn GetInstallProgress<P0, P1>(
                    &self,
                    package: P0,
                    cataloginfo: P1,
                ) -> windows_core::Result<
                    windows_future::IAsyncOperationWithProgress<InstallResult, InstallProgress>,
                >
                where
                    P0: windows_core::Param<CatalogPackage>,
                    P1: windows_core::Param<PackageCatalogInfo>,
                {
                    let this = &windows_core::Interface::cast::<IPackageManager2>(self)?;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).GetInstallProgress)(
                            windows_core::Interface::as_raw(this),
                            package.param().abi(),
                            cataloginfo.param().abi(),
                            &mut result__,
                        )
                        .and_then(|| windows_core::Type::from_abi(result__))
                    }
                }
                pub fn UpgradePackageAsync<P0, P1>(
                    &self,
                    package: P0,
                    options: P1,
                ) -> windows_core::Result<
                    windows_future::IAsyncOperationWithProgress<InstallResult, InstallProgress>,
                >
                where
                    P0: windows_core::Param<CatalogPackage>,
                    P1: windows_core::Param<InstallOptions>,
                {
                    let this = &windows_core::Interface::cast::<IPackageManager3>(self)?;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).UpgradePackageAsync)(
                            windows_core::Interface::as_raw(this),
                            package.param().abi(),
                            options.param().abi(),
                            &mut result__,
                        )
                        .and_then(|| windows_core::Type::from_abi(result__))
                    }
                }
                pub fn Version(&self) -> windows_core::Result<windows_core::HSTRING> {
                    let this = &windows_core::Interface::cast::<IPackageManager7>(self)?;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).Version)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| core::mem::transmute(result__))
                    }
                }
            }
            impl windows_core::RuntimeType for PackageManager {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_class::<Self, IPackageManager>();
            }
            unsafe impl windows_core::Interface for PackageManager {
                type Vtable = <IPackageManager as windows_core::Interface>::Vtable;
                const IID: windows_core::GUID = <IPackageManager as windows_core::Interface>::IID;
            }
            impl windows_core::RuntimeName for PackageManager {
                const NAME: &'static str = "Microsoft.Management.Deployment.PackageManager";
            }
            unsafe impl Send for PackageManager {}
            unsafe impl Sync for PackageManager {}
            #[repr(transparent)]
            #[derive(Clone, Debug, Eq, PartialEq)]
            pub struct PackageVersionId(windows_core::IUnknown);
            windows_core::imp::interface_hierarchy!(
                PackageVersionId,
                windows_core::IUnknown,
                windows_core::IInspectable
            );
            impl PackageVersionId {
                pub fn PackageCatalogId(&self) -> windows_core::Result<windows_core::HSTRING> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).PackageCatalogId)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| core::mem::transmute(result__))
                    }
                }
                pub fn Version(&self) -> windows_core::Result<windows_core::HSTRING> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).Version)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| core::mem::transmute(result__))
                    }
                }
                pub fn Channel(&self) -> windows_core::Result<windows_core::HSTRING> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).Channel)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| core::mem::transmute(result__))
                    }
                }
            }
            impl windows_core::RuntimeType for PackageVersionId {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_class::<Self, IPackageVersionId>();
            }
            unsafe impl windows_core::Interface for PackageVersionId {
                type Vtable = <IPackageVersionId as windows_core::Interface>::Vtable;
                const IID: windows_core::GUID = <IPackageVersionId as windows_core::Interface>::IID;
            }
            impl windows_core::RuntimeName for PackageVersionId {
                const NAME: &'static str = "Microsoft.Management.Deployment.PackageVersionId";
            }
            unsafe impl Send for PackageVersionId {}
            unsafe impl Sync for PackageVersionId {}
            #[repr(transparent)]
            #[derive(Clone, Debug, Eq, PartialEq)]
            pub struct PackageVersionInfo(windows_core::IUnknown);
            windows_core::imp::interface_hierarchy!(
                PackageVersionInfo,
                windows_core::IUnknown,
                windows_core::IInspectable
            );
            impl PackageVersionInfo {
                pub fn GetMetadata(
                    &self,
                    metadatafield: PackageVersionMetadataField,
                ) -> windows_core::Result<windows_core::HSTRING> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).GetMetadata)(
                            windows_core::Interface::as_raw(this),
                            metadatafield,
                            &mut result__,
                        )
                        .map(|| core::mem::transmute(result__))
                    }
                }
                pub fn Id(&self) -> windows_core::Result<windows_core::HSTRING> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).Id)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| core::mem::transmute(result__))
                    }
                }
                pub fn DisplayName(&self) -> windows_core::Result<windows_core::HSTRING> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).DisplayName)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| core::mem::transmute(result__))
                    }
                }
                pub fn Version(&self) -> windows_core::Result<windows_core::HSTRING> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).Version)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| core::mem::transmute(result__))
                    }
                }
                pub fn Channel(&self) -> windows_core::Result<windows_core::HSTRING> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).Channel)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| core::mem::transmute(result__))
                    }
                }
                pub fn PackageFamilyNames(
                    &self,
                ) -> windows_core::Result<windows_collections::IVectorView<windows_core::HSTRING>>
                {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).PackageFamilyNames)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .and_then(|| windows_core::Type::from_abi(result__))
                    }
                }
                pub fn ProductCodes(
                    &self,
                ) -> windows_core::Result<windows_collections::IVectorView<windows_core::HSTRING>>
                {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).ProductCodes)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .and_then(|| windows_core::Type::from_abi(result__))
                    }
                }
                pub fn PackageCatalog(&self) -> windows_core::Result<PackageCatalog> {
                    let this = self;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).PackageCatalog)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .and_then(|| windows_core::Type::from_abi(result__))
                    }
                }
                pub fn HasApplicableInstaller<P0>(&self, options: P0) -> windows_core::Result<bool>
                where
                    P0: windows_core::Param<InstallOptions>,
                {
                    let this = &windows_core::Interface::cast::<IPackageVersionInfo3>(self)?;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).HasApplicableInstaller)(
                            windows_core::Interface::as_raw(this),
                            options.param().abi(),
                            &mut result__,
                        )
                        .map(|| result__)
                    }
                }
                pub fn Publisher(&self) -> windows_core::Result<windows_core::HSTRING> {
                    let this = &windows_core::Interface::cast::<IPackageVersionInfo3>(self)?;
                    unsafe {
                        let mut result__ = core::mem::zeroed();
                        (windows_core::Interface::vtable(this).Publisher)(
                            windows_core::Interface::as_raw(this),
                            &mut result__,
                        )
                        .map(|| core::mem::transmute(result__))
                    }
                }
            }
            impl windows_core::RuntimeType for PackageVersionInfo {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::for_class::<Self, IPackageVersionInfo>();
            }
            unsafe impl windows_core::Interface for PackageVersionInfo {
                type Vtable = <IPackageVersionInfo as windows_core::Interface>::Vtable;
                const IID: windows_core::GUID =
                    <IPackageVersionInfo as windows_core::Interface>::IID;
            }
            impl windows_core::RuntimeName for PackageVersionInfo {
                const NAME: &'static str = "Microsoft.Management.Deployment.PackageVersionInfo";
            }
            unsafe impl Send for PackageVersionInfo {}
            unsafe impl Sync for PackageVersionInfo {}
            #[repr(transparent)]
            #[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
            pub struct PackageVersionMetadataField(pub i32);
            impl PackageVersionMetadataField {
                pub const InstallerType: Self = Self(0i32);
                pub const InstalledScope: Self = Self(1i32);
                pub const InstalledLocation: Self = Self(2i32);
                pub const StandardUninstallCommand: Self = Self(3i32);
                pub const SilentUninstallCommand: Self = Self(4i32);
                pub const PublisherDisplayName: Self = Self(5i32);
            }
            impl windows_core::TypeKind for PackageVersionMetadataField {
                type TypeKind = windows_core::CopyType;
            }
            impl windows_core::RuntimeType for PackageVersionMetadataField {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::from_slice(
                        b"enum(Microsoft.Management.Deployment.PackageVersionMetadataField;i4)",
                    );
            }
            #[repr(transparent)]
            #[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
            pub struct PredefinedPackageCatalog(pub i32);
            impl PredefinedPackageCatalog {
                pub const OpenWindowsCatalog: Self = Self(0i32);
                pub const MicrosoftStore: Self = Self(1i32);
                pub const DesktopFrameworks: Self = Self(2i32);
                pub const OpenWindowsCatalogFont: Self = Self(3i32);
            }
            impl windows_core::TypeKind for PredefinedPackageCatalog {
                type TypeKind = windows_core::CopyType;
            }
            impl windows_core::RuntimeType for PredefinedPackageCatalog {
                const SIGNATURE: windows_core::imp::ConstBuffer =
                    windows_core::imp::ConstBuffer::from_slice(
                        b"enum(Microsoft.Management.Deployment.PredefinedPackageCatalog;i4)",
                    );
            }
        }
    }
}
