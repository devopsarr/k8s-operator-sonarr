# Changelog

## [0.3.0](https://github.com/devopsarr/k8s-operator-sonarr/compare/v0.2.0...v0.3.0) (2026-12-09)


### Features

* add external PostgreSQL database support ([858ae86](https://github.com/devopsarr/k8s-operator-sonarr/commit/858ae86ae5c9b03ef5a8d5aa6427056bf00f62b7))
* **deps:** align with sonarr client 0.1.2 (Sonarr API v4.0.20) ([e25ac91](https://github.com/devopsarr/k8s-operator-sonarr/commit/e25ac9185989ef7ecdc1e10e2f4161d0a2f57bbe))
* **deps:** align with sonarr client 0.1.2 (Sonarr API v4.0.20) ([6229198](https://github.com/devopsarr/k8s-operator-sonarr/commit/622919837070d3761557ab658ab7f1385bf11344))
* move from ring to aws_lc_rs ([320679f](https://github.com/devopsarr/k8s-operator-sonarr/commit/320679f40a1c3ce30ec23ae7c9c592127fbb2ae3))
* postgres database ([b5c86e5](https://github.com/devopsarr/k8s-operator-sonarr/commit/b5c86e5f339db8f52ea4e71a9f3d6633ddbc042a))
* **sonarr:** manage Sonarr host settings from spec.config ([d6e3bf1](https://github.com/devopsarr/k8s-operator-sonarr/commit/d6e3bf1085d5ee6ea69cba0c505a1f87e118c15a))
* **sonarr:** manage Sonarr host settings from spec.config ([e8f1cda](https://github.com/devopsarr/k8s-operator-sonarr/commit/e8f1cdadac13d56a643663400a75b0651cf4f6f6))
* **sonarr:** serve HTTPS from the Sonarr pod with cert-manager support ([9e14a99](https://github.com/devopsarr/k8s-operator-sonarr/commit/9e14a99260783214401a7108b66ee23aece66050))
* **sonarr:** serve HTTPS from the Sonarr pod with cert-manager support ([9e24e84](https://github.com/devopsarr/k8s-operator-sonarr/commit/9e24e8447105810910ed6040027c5c8b0713ed45))


### Bug Fixes

* **api:** rebuild cached Sonarr client when URL or API key changes ([a622801](https://github.com/devopsarr/k8s-operator-sonarr/commit/a62280188b3a1a7267b4322c8604278bc402ca70))
* **api:** rebuild cached Sonarr client when URL or API key changes ([306a49b](https://github.com/devopsarr/k8s-operator-sonarr/commit/306a49b81029cea66f3a1a2844678ebb5076be38))
* **controllers:** reach Sonarr through the in-cluster Service ([98a495b](https://github.com/devopsarr/k8s-operator-sonarr/commit/98a495b061eb8b6d8e815fe7c41bd792c63728a4))
* **crd:** normalize DownloadClientType enum casing ([2ddf925](https://github.com/devopsarr/k8s-operator-sonarr/commit/2ddf925f637f52e12147bec024d67a91de953e07))
* **deps:** adapt code to kube v5 / k8s-openapi 0.29 breaking changes ([351d2b9](https://github.com/devopsarr/k8s-operator-sonarr/commit/351d2b9dbd8d5162ce5e309ba057b2abf2a9bf18))
* **deps:** update rust crate getrandom to 0.4 ([c00ba4c](https://github.com/devopsarr/k8s-operator-sonarr/commit/c00ba4c9e3ef78b057cc2fecfeaa5f454eaa694a))
* **deps:** update rust crate getrandom to 0.4 ([0644da4](https://github.com/devopsarr/k8s-operator-sonarr/commit/0644da432c378a89d82471d029066e2faeef2cbb))
* **deps:** update rust crate kube to v5 ([32c8669](https://github.com/devopsarr/k8s-operator-sonarr/commit/32c86694ea2e973d5d290a5ef6dd02994196486e))
* **deps:** update rust crate kube to v5 ([b8e8765](https://github.com/devopsarr/k8s-operator-sonarr/commit/b8e87653b25c44e0d7280f25bf3b46d81a001c0c))
* **download-client:** send client settings and secrets to Sonarr ([6b046a2](https://github.com/devopsarr/k8s-operator-sonarr/commit/6b046a29b18a6a5d92f51c1f6fc866c45d07a23b))
* Progressing condition, in-cluster Sonarr URL, download client settings ([b7ec05d](https://github.com/devopsarr/k8s-operator-sonarr/commit/b7ec05dc3c336c10a373223d1730c68a8f0831c1))
* review findings ([ba99561](https://github.com/devopsarr/k8s-operator-sonarr/commit/ba99561c2d537d86da3dc68ad869f2545539aba7))
* **security:** generate API keys with cryptographically secure randomness ([85d918a](https://github.com/devopsarr/k8s-operator-sonarr/commit/85d918aab21741899d09513f85a0dac5ad015440))
* **sonarr:** give the user init container its own name ([8780cf7](https://github.com/devopsarr/k8s-operator-sonarr/commit/8780cf715a234d008132c690121e7b70b570017e))
* **sonarr:** give the user init container its own name ([0c04c8c](https://github.com/devopsarr/k8s-operator-sonarr/commit/0c04c8c2f4f258d0c51e63dbf351e1b74ffefce1))
* **sonarr:** report Progressing=False once the instance is ready ([cee6038](https://github.com/devopsarr/k8s-operator-sonarr/commit/cee603870e547a3642a0f771622da76904f126b8))
* **tests:** use a single rustls crypto provider in test builds ([7f468ce](https://github.com/devopsarr/k8s-operator-sonarr/commit/7f468ce967052f181968dd0f773a56042e225696))

## [0.2.0](https://github.com/devopsarr/k8s-operator-sonarr/compare/v0.1.0...v0.2.0) (2026-07-30)


### Features

* bootstrap Sonarr Kubernetes operator ([a4fe677](https://github.com/devopsarr/k8s-operator-sonarr/commit/a4fe67763fdfeb9352a4b9bfe0f2e1b8ab3ecba2))
