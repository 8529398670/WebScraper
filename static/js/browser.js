// The Browser screen: the worker's live Chrome window, for a person to use by
// hand. Pressing the picture presses the page. app.js calls Browser.init().
const Browser = {
	page: null,

	init() {
		Dom.show( Dom.get( "browser-panel" ) , true );
		Dom.onSubmit( Dom.get( "browser-form" ) , ( event ) => this.open( event ) );
		Dom.onSubmit( Dom.get( "browser-type" ) , ( event ) => this.type( event ) );
		Dom.get( "browser-picture" ).addEventListener( "click" , ( event ) => this.click( event ) );
		Dom.all( "[data-browser-key]" ).forEach( ( button ) => Dom.onPress( button , () => this.act( { action: "key" , key: button.dataset.browserKey } ) ) );
		Dom.onPress( Dom.get( "browser-up" ) , () => this.act( { action: "scroll" , up: true } ) );
		Dom.onPress( Dom.get( "browser-down" ) , () => this.act( { action: "scroll" } ) );
		Dom.onPress( Dom.get( "browser-back" ) , () => this.act( { action: "back" } ) );
		Dom.onPress( Dom.get( "browser-look" ) , () => this.act( { action: "look" } ) );
		Dom.onPress( Dom.get( "browser-close" ) , () => this.close() );
	},

	send( path , body ) {
		return Api.post( `/api/browser/${path}` , body );
	},

	show( page ) {
		this.page = page;
		const picture = Dom.get( "browser-picture" );
		picture.setAttribute( "src" , `data:image/jpeg;base64,${page.picture}` );
		picture.setAttribute( "alt" , page.title );
		Dom.text( Dom.get( "browser-address" ) , page.url );
		Dom.show( Dom.get( "browser-window" ) , true );
	},

	async open( event ) {
		event.preventDefault();
		this.show( await this.send( "open" , { url: Dom.get( "browser-url" ).value.trim() , picture: true } ) );
	},

	async act( body ) {
		this.show( await this.send( "use" , { ...body , picture: true } ) );
	},

	async click( event ) {
		const picture = event.currentTarget;
		if ( picture.getAttribute( "aria-busy" ) === "true" ) return;
		const box = picture.getBoundingClientRect();
		const x = Math.round( ( event.clientX - box.left ) / box.width * this.page.width );
		const y = Math.round( ( event.clientY - box.top ) / box.height * this.page.height );
		await Dom.busy( picture , () => this.act( { action: "click" , x , y } ) );
	},

	async type( event ) {
		event.preventDefault();
		const field = Dom.get( "browser-text" );
		await this.act( { action: "type" , text: field.value } );
		field.value = "";
	},

	async close() {
		await this.send( "close" , {} );
		Dom.show( Dom.get( "browser-window" ) , false );
	},
};
