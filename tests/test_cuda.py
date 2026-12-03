import pytest


def test_preparar_cuda_idempotente():
    from tradutor.cuda_dlls import preparar_cuda

    preparar_cuda()
    preparar_cuda()  # não levanta


@pytest.mark.gpu
def test_ctranslate2_enxerga_gpu():
    from tradutor.cuda_dlls import preparar_cuda

    preparar_cuda()
    import ctranslate2

    assert ctranslate2.get_cuda_device_count() >= 1
