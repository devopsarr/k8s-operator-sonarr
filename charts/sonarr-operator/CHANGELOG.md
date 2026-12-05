# Changelog

## [0.3.0](https://github.com/devopsarr/k8s-operator-sonarr/compare/sonarr-operator-chart-v0.2.0...sonarr-operator-chart-v0.3.0) (2026-12-05)


### Features

* add external PostgreSQL database support ([858ae86](https://github.com/devopsarr/k8s-operator-sonarr/commit/858ae86ae5c9b03ef5a8d5aa6427056bf00f62b7))
* postgres database ([b5c86e5](https://github.com/devopsarr/k8s-operator-sonarr/commit/b5c86e5f339db8f52ea4e71a9f3d6633ddbc042a))
* **sonarr:** manage Sonarr host settings from spec.config ([d6e3bf1](https://github.com/devopsarr/k8s-operator-sonarr/commit/d6e3bf1085d5ee6ea69cba0c505a1f87e118c15a))
* **sonarr:** manage Sonarr host settings from spec.config ([e8f1cda](https://github.com/devopsarr/k8s-operator-sonarr/commit/e8f1cdadac13d56a643663400a75b0651cf4f6f6))
* **sonarr:** serve HTTPS from the Sonarr pod with cert-manager support ([9e14a99](https://github.com/devopsarr/k8s-operator-sonarr/commit/9e14a99260783214401a7108b66ee23aece66050))
* **sonarr:** serve HTTPS from the Sonarr pod with cert-manager support ([9e24e84](https://github.com/devopsarr/k8s-operator-sonarr/commit/9e24e8447105810910ed6040027c5c8b0713ed45))


### Bug Fixes

* **crd:** normalize DownloadClientType enum casing ([2ddf925](https://github.com/devopsarr/k8s-operator-sonarr/commit/2ddf925f637f52e12147bec024d67a91de953e07))
* **deps:** adapt code to kube v5 / k8s-openapi 0.29 breaking changes ([351d2b9](https://github.com/devopsarr/k8s-operator-sonarr/commit/351d2b9dbd8d5162ce5e309ba057b2abf2a9bf18))
* **deps:** update rust crate kube to v5 ([32c8669](https://github.com/devopsarr/k8s-operator-sonarr/commit/32c86694ea2e973d5d290a5ef6dd02994196486e))
* review findings ([ba99561](https://github.com/devopsarr/k8s-operator-sonarr/commit/ba99561c2d537d86da3dc68ad869f2545539aba7))
* **sonarr:** give the user init container its own name ([8780cf7](https://github.com/devopsarr/k8s-operator-sonarr/commit/8780cf715a234d008132c690121e7b70b570017e))
* **sonarr:** give the user init container its own name ([0c04c8c](https://github.com/devopsarr/k8s-operator-sonarr/commit/0c04c8c2f4f258d0c51e63dbf351e1b74ffefce1))

## [0.2.0](https://github.com/devopsarr/k8s-operator-sonarr/compare/sonarr-operator-chart-v0.1.0...sonarr-operator-chart-v0.2.0) (2026-07-30)


### Features

* bootstrap Sonarr Kubernetes operator ([a4fe677](https://github.com/devopsarr/k8s-operator-sonarr/commit/a4fe67763fdfeb9352a4b9bfe0f2e1b8ab3ecba2))
