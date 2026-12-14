# Microsoft Store MSIX submissions

The Windows release workflow creates the Inno Setup installer `.exe`. The Store workflow downloads that release asset, converts it to MSIX with the Microsoft MSIX Packaging Tool, then submits the package with Microsoft's Store CLI.

## One-time setup

The app must already be published in the Microsoft Store, and the Store CLI automation currently supports free products. Register an Entra application, associate it with Partner Center, and assign it the Manager role before creating the GitHub secrets below.

1. In MSIX Packaging Tool, enable **Generate a command line file with each package** and repeat the successful conversion of a Felrax release installer. Save the generated template as `desktop/packaging/windows/msix/ConversionTemplate.xml`.
2. Keep the package name and publisher from the current Store package in that template. Do not add signing credentials or passwords to the template. The workflow supplies the installer path, silent Inno Setup arguments, output path, and package version.
3. Configure a Windows x64 self-hosted GitHub Actions runner with the label `msix-packaging`. Install the MSIX Packaging Tool, enable `MsixPackagingTool.exe` on `PATH`, and configure a clean conversion VM if the template uses one. The runner needs administrator access to the packaging environment. Microsoft recommends converting on a clean machine because the tool captures installer changes.
4. Create a GitHub Actions environment named `microsoft-store`. Add these secrets to it:

   - `AZURE_AD_TENANT_ID`
   - `AZURE_AD_APPLICATION_CLIENT_ID`
   - `AZURE_AD_APPLICATION_SECRET`
   - `SELLER_ID`

   Add the Store product ID as the environment variable `MSSTORE_PRODUCT_ID`. Configure required reviewers for this environment so the workflow waits for approval before it receives the Store credentials and submits a package.

## Submit an update

Run **Publish Windows MSIX to Microsoft Store** from the GitHub Actions tab. Enter a published Felrax release tag and an MSIX version with four numeric parts, such as `1.2.3.0`.

The package version must be higher than the version currently in the Store. For Store MSIX packages, keep the fourth component at `0`. The first component must be at least `1`, and each numeric component must be no greater than `65535`.

The workflow is manually triggered so an RC or beta is submitted only when selected. The Store submission still goes through Microsoft's certification process.
