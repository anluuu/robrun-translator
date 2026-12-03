from tradutor.tecla import ControladorTecla


def montar():
    apertos, soltos = [], []
    c = ControladorTecla("t", lambda: apertos.append(1), soltos.append, relogio=lambda: 5.0)
    return c, apertos, soltos


def test_auto_repeat_gera_uma_gravacao():
    c, apertos, soltos = montar()
    for _ in range(10):
        c.evento_apertou("t")
    c.evento_soltou("t")
    assert apertos == [1] and soltos == [5.0]


def test_outras_teclas_ignoradas():
    c, apertos, soltos = montar()
    c.evento_apertou("w")
    c.evento_soltou("w")
    assert apertos == [] and soltos == []


def test_maiuscula_conta():
    c, apertos, soltos = montar()
    c.evento_apertou("T")
    c.evento_soltou("T")
    assert apertos == [1] and soltos == [5.0]


def test_soltar_sem_apertar_ignorado():
    c, apertos, soltos = montar()
    c.evento_soltou("t")
    assert soltos == []


def test_segunda_frase_depois_de_soltar():
    c, apertos, soltos = montar()
    c.evento_apertou("t")
    c.evento_soltou("t")
    c.evento_apertou("t")
    c.evento_soltou("t")
    assert apertos == [1, 1] and soltos == [5.0, 5.0]
