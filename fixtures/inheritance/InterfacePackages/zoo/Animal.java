package zoo;

public interface Animal extends Named, Origin {
    int LEGS = 4;

    Animal parent();
}

interface Origin {
    String ORIGIN = "earth ";
}
