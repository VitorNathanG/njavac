import boxes.Carton;
import boxes.TextCarton;

public class CreationAfterTypeArguments extends TextCarton {
    Carton<String>.Flap declared;
    Object created = new Carton<String>.Flap(); // error: NJP0001
}
